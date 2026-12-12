#![forbid(unsafe_code)]
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

#[cfg(feature = "app")]
pub mod adapters;
mod agent;
pub mod memory;
mod text;
pub mod trace;

pub use agent::{Agent, Approved, Cue, Decision, Key, Model, Receipt, Review, Shown};

use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
};

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Change {
    pub field: String,
    pub value: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Hash, Serialize, Deserialize)]
pub struct Observation {
    pub scope: String,
    pub item: String,
    pub revision: String,
    pub facts: BTreeMap<String, String>,
    pub fields: BTreeMap<String, String>,
}

fn valid_labels<'a>(mut labels: impl Iterator<Item = &'a String>) -> bool {
    let mut keys = BTreeSet::new();
    labels.all(|label| {
        let key = text::label_key(label);
        text::identifier(label) && !text::sensitive(label) && !key.is_empty() && keys.insert(key)
    })
}

fn valid_evidence<'a>(
    scope: &str,
    item: &str,
    facts: &BTreeMap<String, String>,
    fields: impl Iterator<Item = &'a String>,
) -> bool {
    text::identifier(scope)
        && text::identifier(item)
        && valid_labels(facts.keys())
        && facts.values().all(|v| text::visible(v))
        && valid_labels(fields)
}

impl Observation {
    fn valid(&self) -> bool {
        text::identifier(&self.revision)
            && valid_evidence(&self.scope, &self.item, &self.facts, self.fields.keys())
    }

    fn permits(&self, changes: &[Change]) -> bool {
        let mut seen = BTreeSet::new();
        (1..=16).contains(&changes.len())
            && changes.iter().all(|edit| {
                seen.insert(&edit.field)
                    && text::visible(&edit.value)
                    && self.fields.get(&edit.field).is_some_and(String::is_empty)
            })
    }
}

pub trait Surface {
    fn focused(&self) -> Option<&str> {
        None
    }
    fn can_present(&self, _changes: &[Change]) -> bool {
        true
    }
    fn committed(&self) -> Option<&Observation> {
        None
    }
    fn demonstrated(&self, _field: &str) -> bool {
        true
    }
    fn read(&mut self) -> io::Result<Observation>;
    fn write(&mut self, approved: Approved<'_>) -> io::Result<()>;
}

impl<T: Surface + ?Sized> Surface for &mut T {
    fn focused(&self) -> Option<&str> {
        (**self).focused()
    }
    fn can_present(&self, changes: &[Change]) -> bool {
        (**self).can_present(changes)
    }
    fn read(&mut self) -> io::Result<Observation> {
        (**self).read()
    }
    fn write(&mut self, approved: Approved<'_>) -> io::Result<()> {
        (**self).write(approved)
    }
    fn committed(&self) -> Option<&Observation> {
        (**self).committed()
    }
    fn demonstrated(&self, field: &str) -> bool {
        (**self).demonstrated(field)
    }
}
