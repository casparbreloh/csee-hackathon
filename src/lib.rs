pub mod adapters;
mod agent;
pub mod memory;
mod text;
pub mod trace;

pub use adapters::Surface;
pub use agent::{Agent, Approved, Cue, Decision, Key, Model, Receipt, Review, Shown};

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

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

impl Observation {
    fn valid(&self) -> bool {
        let mut keys = BTreeSet::new();
        let unique = |s: &str| text::visible(s) && !s.chars().any(char::is_control);
        [&self.scope, &self.item, &self.revision]
            .into_iter()
            .all(|v| unique(v))
            && self
                .facts
                .iter()
                .all(|(k, v)| unique(k) && !text::sensitive(k) && text::visible(v))
            && self.fields.keys().all(|label| {
                let key = text::visible_key(label).to_lowercase();
                let key = key.trim_end_matches(':').trim();
                unique(label)
                    && !text::sensitive(label)
                    && !key.is_empty()
                    && keys.insert(key.to_owned())
            })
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
