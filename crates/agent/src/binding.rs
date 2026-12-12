use crate::{
    Cell, Change, DecisionError, ExampleFacts, Facts, Field, MatchContext, Matcher, Target, Usage,
    decision::{NFC, canonical_keys, safe_text, unique, visible, visible_key},
    matching::{comparable, current_key},
    plan::edits,
};
use carry_model::json::{object, objects, unique_fields};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, btree_map::Entry},
    path::Path,
};

#[derive(Deserialize, Serialize, Eq, PartialEq)]
pub struct Routine(#[serde(deserialize_with = "object")] Evidence);

#[derive(Deserialize, Serialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
struct Evidence {
    #[serde(deserialize_with = "objects")]
    examples: Vec<Example>,
    #[serde(deserialize_with = "object")]
    current: Snapshot,
}

#[derive(Deserialize, Serialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
struct Example {
    item: String,
    #[serde(deserialize_with = "unique_fields")]
    facts: Facts,
    #[serde(default, deserialize_with = "unique_fields")]
    values: Facts,
    #[serde(deserialize_with = "edits")]
    changes: Vec<Change>,
}

#[derive(Deserialize, Serialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    item: String,
    session: String,
    focused: String,
    complete: bool,
    #[serde(deserialize_with = "unique_fields")]
    facts: Facts,
    #[serde(default, deserialize_with = "unique_fields")]
    values: Facts,
    #[serde(deserialize_with = "objects")]
    slots: Vec<Slot>,
}

#[derive(Deserialize, Serialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
struct Slot {
    item: String,
    handle: String,
    app: String,
    #[serde(deserialize_with = "object")]
    target: Supported,
}

#[derive(Deserialize, Serialize, Eq, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Supported {
    Cells {
        table: String,
        row: String,
        #[serde(deserialize_with = "edits")]
        columns: Vec<Input>,
    },
    Text {
        focus: String,
        #[serde(deserialize_with = "edits")]
        fields: Vec<Input>,
    },
    File {
        name: String,
        from: String,
        available: Vec<String>,
    },
}

#[derive(Deserialize, Serialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
struct Input {
    label: String,
    observed: String,
    #[serde(default)]
    replace: String,
    rule: Rule,
}

#[derive(Deserialize, Serialize, Eq, PartialEq)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum Rule {
    Current(String),
    Fixed(Vec<String>),
    Fallback(#[serde(deserialize_with = "object")] Fallback),
}

#[derive(Deserialize, Serialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
struct Fallback {
    fact: String,
    allowed: Vec<String>,
}

pub struct Preview<'a> {
    source_id: &'a str,
    runs: usize,
    routine: &'a Routine,
    changes: Vec<Change>,
}

fn allowed(choices: &[String], value: &str) -> bool {
    unique(choices) && choices.iter().any(|c| c == value)
}

fn changed(before: &str, after: &str) -> bool {
    let lines = |s: &str| s.replace("\r\n", "\n").replace('\r', "\n");
    if !safe_text(before) || !visible(after) || before == after {
        return false;
    }
    let before = NFC.normalize(before);
    let after = NFC.normalize(after);
    if before.contains('\r') || after.contains('\r') {
        lines(&before) != lines(&after)
    } else {
        before != after
    }
}

impl Preview<'_> {
    pub fn source_id(&self) -> &str {
        self.source_id
    }

    pub fn runs(&self) -> usize {
        self.runs
    }

    pub(crate) fn into_changes(self) -> Vec<Change> {
        self.changes
    }

    pub fn changes_at(&self, current: &Routine) -> Option<&[Change]> {
        (self.routine == current).then_some(&self.changes)
    }

    pub(crate) fn kinds(&self) -> Vec<&'static str> {
        self.changes
            .iter()
            .map(|change| change.target.kind())
            .collect()
    }
}

impl Supported {
    fn unique_labels(&self) -> bool {
        match self {
            Self::Cells { columns, .. } => {
                unique(columns.iter().map(|c| visible_key(&c.label).to_lowercase()))
            }
            Self::Text { fields, .. } => unique(
                fields
                    .iter()
                    .map(|f| visible_key(&f.label).trim_end_matches(':').to_lowercase()),
            ),
            Self::File { .. } => true,
        }
    }
}

impl Example {
    fn fields<'b, T>(
        &self,
        current: &Facts,
        slots: &[Input],
        prior: impl ExactSizeIterator<Item = (&'b String, &'b String, &'b Option<String>, bool)>,
        make: impl Fn(Field) -> T,
    ) -> Option<(Vec<T>, String)> {
        if slots.len() != prior.len() {
            return None;
        }
        let mut output = Vec::with_capacity(slots.len());
        let mut summary = String::from("Fill");
        for (slot, (label, old, before, guessed)) in slots.iter().zip(prior) {
            if &slot.label != label
                || !safe_text(label)
                || slot.observed != slot.replace
                || before.as_deref().is_some_and(|prior| !changed(prior, old))
            {
                return None;
            }
            let (value, guess) = match &slot.rule {
                Rule::Current(fact)
                    if !guessed && visible(old) && self.values.get(fact) == Some(old) =>
                {
                    (current.get(fact)?, false)
                }
                Rule::Fixed(options) if !guessed && allowed(options, old) => (old, false),
                Rule::Fallback(fallback)
                    if current.get(&fallback.fact)?.is_empty()
                        && allowed(&fallback.allowed, old) =>
                {
                    (old, true)
                }
                _ => return None,
            };
            if !changed(&slot.observed, value) {
                return None;
            }
            summary.push_str(if output.is_empty() { " " } else { ", " });
            summary.push_str(label);
            output.push(make(Field {
                label: label.clone(),
                value: value.clone(),
                before: Some(slot.observed.clone()),
                guessed: guess,
            }));
        }
        Some((output, summary))
    }

    fn change(&self, snapshot: &Snapshot, slot: &Slot, prior: &Change) -> Option<Change> {
        if slot.app != prior.app || slot.item != snapshot.item {
            return None;
        }
        let (target, summary) = match (&slot.target, &prior.target) {
            (
                Supported::Cells {
                    table,
                    row,
                    columns,
                },
                Target::Cells {
                    table: old,
                    row: id,
                    values,
                },
            ) if visible(table) && table == old && row == &slot.item && id == &self.item => {
                let (values, summary) = self.fields(
                    &snapshot.values,
                    columns,
                    values
                        .iter()
                        .map(|c| (&c.column, &c.value, &c.before, c.guessed)),
                    |field| Cell {
                        column: field.label,
                        value: field.value,
                        before: field.before,
                        guessed: field.guessed,
                    },
                )?;
                (
                    Target::Cells {
                        table: table.clone(),
                        row: row.clone(),
                        values,
                    },
                    summary,
                )
            }
            (Supported::Text { focus, fields }, Target::Text { fields: old })
                if fields.first().is_some_and(|f| f.label == *focus) =>
            {
                let (fields, summary) = self.fields(
                    &snapshot.values,
                    fields,
                    old.iter()
                        .map(|f| (&f.label, &f.value, &f.before, f.guessed)),
                    |field| field,
                )?;
                (Target::Text { fields }, summary)
            }
            (
                Supported::File {
                    name,
                    from,
                    available,
                },
                Target::File {
                    name: old,
                    from: origin,
                    to,
                },
            ) if identifies(old, &self.item)
                && identifies(name, &slot.item)
                && Path::new(old).extension() == Path::new(name).extension()
                && visible(from)
                && from == origin
                && visible_key(from) != visible_key(to)
                && allowed(available, to) =>
            {
                (
                    Target::File {
                        name: name.clone(),
                        from: from.clone(),
                        to: to.clone(),
                    },
                    "Move file".to_owned(),
                )
            }
            _ => return None,
        };
        Some(Change {
            app: slot.app.clone(),
            target,
            summary,
        })
    }

    fn bind<'a>(&'a self, routine: &'a Routine) -> Option<Preview<'a>> {
        let snapshot = &routine.0.current;
        if self.changes.len() != snapshot.slots.len() || !unique(self.values.keys()) {
            return None;
        }
        let changes = snapshot
            .slots
            .iter()
            .zip(&self.changes)
            .map(|(slot, change)| self.change(snapshot, slot, change))
            .collect::<Option<_>>()?;
        Some(Preview {
            source_id: &self.item,
            runs: 1,
            routine,
            changes,
        })
    }
}

fn identifies(name: &str, item: &str) -> bool {
    let path = Path::new(name);
    safe_text(name)
        && path.file_name() == Some(name.as_ref())
        && path.file_stem() == Some(item.as_ref())
}

#[derive(Clone, Copy, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RoutineKind {
    Cells,
    Text,
    File,
    Compound,
}

impl Routine {
    pub fn supports_identity(&self, keys: &[&str]) -> bool {
        let Evidence { current, examples } = &self.0;
        canonical_keys(keys.iter().copied(), crate::matching::valid).is_some()
            && keys.iter().all(|&key| {
                current.facts.contains_key(key)
                    && examples.iter().all(|row| row.facts.contains_key(key))
            })
    }

    pub fn target_kind(&self) -> Option<RoutineKind> {
        match self.0.current.slots.as_slice() {
            [] => None,
            [slot] => Some(match slot.target {
                Supported::Cells { .. } => RoutineKind::Cells,
                Supported::Text { .. } => RoutineKind::Text,
                Supported::File { .. } => RoutineKind::File,
            }),
            _ => Some(RoutineKind::Compound),
        }
    }

    pub fn from_json(bytes: &[u8]) -> serde_json::Result<Self> {
        serde_json::from_slice(bytes)
    }

    pub async fn preview(
        &self,
        matcher: Matcher<'_>,
    ) -> Result<Option<Preview<'_>>, DecisionError> {
        self.decide(matcher, &mut None).await
    }

    pub(crate) fn example_count(&self) -> usize {
        self.0.examples.len()
    }

    pub(crate) async fn decide(
        &self,
        matcher: Matcher<'_>,
        usage: &mut Option<Usage>,
    ) -> Result<Option<Preview<'_>>, DecisionError> {
        let Evidence {
            examples,
            current: snapshot,
        } = &self.0;
        let slots = &snapshot.slots;
        if !snapshot.complete
            || !unique(snapshot.values.keys())
            || !visible(&snapshot.session)
            || slots.first().is_none_or(|s| s.handle != snapshot.focused)
            || !unique(slots.iter().map(|s| &s.handle))
            || !unique(slots.iter().map(|s| &s.app))
            || slots.iter().any(|s| !s.target.unique_labels())
            || !unique(examples.iter().map(|e| &e.item).chain([&snapshot.item]))
        {
            return Ok(None);
        }
        let exact = if matches!(matcher, Matcher::Identity) {
            let Some((_, key)) = current_key(&snapshot.facts) else {
                return Ok(None);
            };
            Some(key)
        } else {
            None
        };
        let mut groups = BTreeMap::new();
        for example in examples {
            let Some(key) = comparable(&example.facts, &snapshot.facts) else {
                return Ok(None);
            };
            if exact.as_ref().is_some_and(|current| current != &key) {
                continue;
            }
            let next = example.bind(self);
            match groups.entry(key) {
                Entry::Vacant(slot) => {
                    slot.insert((&example.facts, next));
                }
                Entry::Occupied(slot) => {
                    let (_, preview) = slot.into_mut();
                    match (preview.as_mut(), next) {
                        (Some(prior), Some(other)) if prior.changes == other.changes => {
                            prior.runs += 1;
                            prior.source_id = prior.source_id.min(other.source_id);
                        }
                        _ => *preview = None,
                    }
                }
            }
        }
        if let Some(key) = exact {
            return Ok(groups.remove(&key).and_then(|(_, preview)| preview));
        }
        let (examples, mut previews): (Vec<_>, Vec<_>) = groups
            .into_values()
            .map(|(facts, preview)| {
                (
                    ExampleFacts {
                        facts: facts.clone(),
                    },
                    preview,
                )
            })
            .unzip();
        let facts = MatchContext {
            current: snapshot.facts.clone(),
            examples,
        };
        let index = matcher
            .select_inner(&facts, usage, |i| previews[i].is_some())
            .await?;
        Ok(index.and_then(|i| previews[i].take()))
    }
}
