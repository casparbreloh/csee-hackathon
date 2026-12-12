use crate::{
    Cell, Field, Routine, Target,
    live::{Desk, position, revision},
    text::same_label,
};
use carry_observation::changes::{ChangeEvent, Edit};
use serde_json::{Map, Value, json};
use std::{
    collections::{BTreeMap, VecDeque},
    path::Path,
};

mod completion;

pub use completion::{TableCompletion, TableEvidence, complete_table};

const MIN_EXAMPLES: usize = 2;
const MAX_EXAMPLES: usize = 16;
const FACT: &str = "routine";

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ItemKey(String);

impl ItemKey {
    pub fn new(key: impl Into<String>) -> Self {
        Self(key.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl From<&str> for ItemKey {
    fn from(key: &str) -> Self {
        Self::new(key)
    }
}

impl From<String> for ItemKey {
    fn from(key: String) -> Self {
        Self(key)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ObservedEdit {
    pub at_ms: u64,
    pub app: String,
    pub item: ItemKey,
    pub target: Target,
}

impl ObservedEdit {
    pub fn from_change(event: &ChangeEvent) -> Option<Self> {
        let named = |text: &str| (!blank(text)).then(|| text.to_owned());
        let (item, target) = match &event.change {
            Edit::Cell {
                table,
                row_key,
                column,
                before,
                after,
                ..
            } => (
                named(row_key)?,
                Target::Cells {
                    table: table.clone(),
                    row: row_key.clone(),
                    values: vec![Cell {
                        column: column.clone(),
                        value: after.clone(),
                        before: Some(before.clone()),
                        guessed: false,
                    }],
                },
            ),
            Edit::Field {
                label,
                before,
                after,
                ..
            } => (
                named(event.window.as_deref()?)?,
                Target::Text {
                    fields: vec![Field {
                        label: named(label.as_deref()?)?,
                        value: after.clone(),
                        before: Some(before.clone()),
                        guessed: false,
                    }],
                },
            ),
            Edit::FileMove {
                name,
                from_folder,
                to_folder,
            } => (
                stem(name)?,
                Target::File {
                    name: name.clone(),
                    from: from_folder.clone(),
                    to: to_folder.clone(),
                },
            ),
        };
        let edit = Self {
            at_ms: event.at_ms,
            app: event.app.name.clone(),
            item: ItemKey::new(item),
            target,
        };
        well_formed(&edit).then_some(edit)
    }
}

pub(crate) fn stem(name: &str) -> Option<String> {
    let path = Path::new(name);
    (path.file_name() == Some(name.as_ref()))
        .then(|| path.file_stem()?.to_str())
        .flatten()
        .filter(|stem| !blank(stem))
        .map(str::to_owned)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    Table(String),
    Form(Vec<String>),
    Folder(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Landing {
    pub app: String,
    pub place: Place,
    pub item: ItemKey,
    pub session_id: String,
    pub at_ms: u64,
    pub expires_at_ms: u64,
}

#[derive(Clone, Debug, Default)]
pub struct History {
    edits: VecDeque<(ObservedEdit, Option<String>)>,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Shape {
    Cells { table: String, columns: Vec<String> },
    Text { labels: Vec<String> },
    File { from: String, to: String },
}

#[derive(Clone, Debug)]
struct Delta {
    before: Option<String>,
    after: String,
}

#[derive(Clone, Debug)]
enum Net {
    Cells {
        table: String,
        cells: Cells,
    },
    Text {
        fields: Fields,
    },
    File {
        name: String,
        from: String,
        to: String,
    },
}

#[derive(Clone, Debug)]
struct Example {
    app: String,
    item: ItemKey,
    at_ms: u64,
    net: Net,
    observation_id: Option<String>,
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Pattern {
    app: String,
    shape: Shape,
}

#[derive(PartialEq, Eq)]
pub(crate) struct Demonstration {
    item: ItemKey,
    at_ms: u64,
    pub(crate) observation_id: Option<String>,
}

impl From<Example> for Demonstration {
    fn from(example: Example) -> Self {
        Self {
            item: example.item,
            at_ms: example.at_ms,
            observation_id: example.observation_id,
        }
    }
}

impl Delta {
    fn describe(&self, name: &str) -> String {
        match self.before.as_deref().filter(|before| !blank(before)) {
            Some(before) => format!("{name} {before} → {}", self.after),
            None => format!("{name} → {}", self.after),
        }
    }
}

impl Net {
    fn describe(&self) -> String {
        match self {
            Net::Cells { table, cells } => format!(
                "{table}: {}",
                cells
                    .iter()
                    .map(|(column, delta)| delta.describe(column))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            Net::Text { fields } => format!(
                "form: {}",
                fields
                    .values()
                    .map(|(label, delta)| delta.describe(label))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            Net::File { name, from, to } => format!("file {name}: {from} → {to}"),
        }
    }
}

impl Example {
    fn describe(&self) -> String {
        format!(
            "{} · {} · {}",
            self.app,
            self.item.as_str(),
            self.net.describe()
        )
    }
}

impl Pattern {
    pub(crate) fn title(&self) -> &'static str {
        match self.shape {
            Shape::Cells { .. } => "Repeated table edit",
            Shape::Text { .. } => "Repeated field edit",
            Shape::File { .. } => "Repeated file move",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Learned {
    app: String,
    shape: Shape,
    examples: Vec<Example>,
}

fn label_key(label: &str) -> String {
    label.trim().trim_end_matches(':').trim().to_lowercase()
}

fn blank(text: &str) -> bool {
    text.trim().is_empty()
}

fn stem_names(name: &str, item: &ItemKey) -> bool {
    let path = Path::new(name);
    path.file_name() == Some(name.as_ref()) && path.file_stem() == Some(item.as_str().as_ref())
}

fn well_formed(edit: &ObservedEdit) -> bool {
    if blank(&edit.app) || blank(edit.item.as_str()) {
        return false;
    }
    match &edit.target {
        Target::Cells { table, row, values } => {
            !blank(table)
                && row == edit.item.as_str()
                && !values.is_empty()
                && values.iter().all(|cell| !blank(&cell.column))
        }
        Target::Text { fields } => {
            !fields.is_empty() && fields.iter().all(|field| !blank(&field.label))
        }
        Target::File { name, from, to } => {
            stem_names(name, &edit.item) && !blank(from) && !blank(to) && from != to
        }
    }
}

fn merge(slot: &mut Cells, key: String, before: &Option<String>, after: &str) {
    slot.entry(key)
        .and_modify(|value| value.after = after.to_owned())
        .or_insert_with(|| Delta {
            before: before.clone(),
            after: after.to_owned(),
        });
}

impl Net {
    fn scope(&self) -> (&'static str, &str) {
        match self {
            Net::Cells { table, .. } => ("cells", table),
            Net::Text { .. } => ("text", ""),
            Net::File { .. } => ("file", ""),
        }
    }

    fn start(target: &Target) -> Self {
        match target {
            Target::Cells { table, .. } => Net::Cells {
                table: table.clone(),
                cells: BTreeMap::new(),
            },
            Target::Text { .. } => Net::Text {
                fields: BTreeMap::new(),
            },
            Target::File { name, from, to } => Net::File {
                name: name.clone(),
                from: from.clone(),
                to: to.clone(),
            },
        }
    }

    fn fold(&mut self, target: &Target) {
        match (self, target) {
            (Net::Cells { cells, .. }, Target::Cells { values, .. }) => {
                for cell in values {
                    merge(cells, cell.column.clone(), &cell.before, &cell.value);
                }
            }
            (Net::Text { fields: net }, Target::Text { fields }) => {
                for field in fields {
                    let entry = net.entry(label_key(&field.label)).or_insert_with(|| {
                        (
                            field.label.clone(),
                            Delta {
                                before: field.before.clone(),
                                after: field.value.clone(),
                            },
                        )
                    });
                    entry.0 = field.label.clone();
                    entry.1.after = field.value.clone();
                }
            }
            (
                Net::File { name, to, .. },
                Target::File {
                    name: next,
                    to: last,
                    ..
                },
            ) => {
                name.clone_from(next);
                to.clone_from(last);
            }
            _ => {}
        }
    }

    fn settled(mut self) -> Option<Self> {
        let moved = |value: &Delta| value.before.as_deref() != Some(value.after.as_str());
        match &mut self {
            Net::Cells { cells, .. } => {
                cells.retain(|_, value| moved(value));
                (!cells.is_empty()).then_some(self)
            }
            Net::Text { fields } => {
                fields.retain(|_, (_, value)| moved(value));
                (!fields.is_empty()).then_some(self)
            }
            Net::File { from, to, .. } => (from != to).then_some(self),
        }
    }

    fn shape(&self) -> Shape {
        match self {
            Net::Cells { table, cells } => Shape::Cells {
                table: table.clone(),
                columns: cells.keys().cloned().collect(),
            },
            Net::Text { fields } => Shape::Text {
                labels: fields.keys().cloned().collect(),
            },
            Net::File { from, to, .. } => Shape::File {
                from: from.clone(),
                to: to.clone(),
            },
        }
    }
}

fn scope(target: &Target) -> (&'static str, &str) {
    match target {
        Target::Cells { table, .. } => ("cells", table),
        other => (other.kind(), ""),
    }
}

impl Shape {
    fn fits(&self, place: &Place) -> bool {
        match (self, place) {
            (Shape::Cells { table, .. }, Place::Table(at)) => table == at,
            (Shape::Text { labels }, Place::Form(present)) => labels
                .iter()
                .all(|label| present.iter().any(|seen| label_key(seen) == *label)),
            (Shape::File { from, .. }, Place::Folder(at)) => from == at,
            _ => false,
        }
    }
}

impl History {
    pub const CAPACITY: usize = 256;

    pub fn record(&mut self, edit: ObservedEdit) -> bool {
        self.record_at(edit, None)
    }

    pub(crate) fn record_at(&mut self, edit: ObservedEdit, observation_id: Option<&str>) -> bool {
        if !well_formed(&edit) {
            return false;
        }
        if self.edits.len() == Self::CAPACITY {
            self.edits.pop_front();
        }
        self.edits
            .push_back((edit, observation_id.map(str::to_owned)));
        true
    }

    pub fn len(&self) -> usize {
        self.edits.len()
    }

    pub fn is_empty(&self) -> bool {
        self.edits.is_empty()
    }

    pub fn clear(&mut self) {
        self.edits.clear();
    }

    pub(crate) fn learns(&self, app: &str, kind: &str) -> bool {
        let mut shapes: Vec<(Shape, usize)> = Vec::new();
        for example in self.examples() {
            if example.app != app || example.net.scope().0 != kind {
                continue;
            }
            let shape = example.net.shape();
            match shapes.iter_mut().find(|(seen, _)| *seen == shape) {
                Some((_, count)) => *count += 1,
                None => shapes.push((shape, 1)),
            }
        }
        shapes.iter().any(|(_, count)| *count >= MIN_EXAMPLES)
    }

    fn examples(&self) -> Vec<Example> {
        let mut examples: Vec<Example> = Vec::new();
        for (edit, observation_id) in &self.edits {
            let found = examples.iter_mut().find(|example| {
                example.app == edit.app
                    && example.item == edit.item
                    && example.net.scope() == scope(&edit.target)
            });
            match found {
                Some(example) => {
                    if edit.at_ms >= example.at_ms {
                        example.at_ms = edit.at_ms;
                        example.observation_id.clone_from(observation_id);
                    }
                    example.net.fold(&edit.target);
                }
                None => {
                    let mut net = Net::start(&edit.target);
                    net.fold(&edit.target);
                    examples.push(Example {
                        app: edit.app.clone(),
                        item: edit.item.clone(),
                        at_ms: edit.at_ms,
                        net,
                        observation_id: observation_id.clone(),
                    });
                }
            }
        }
        let mut settled: Vec<Example> = examples
            .into_iter()
            .filter_map(|example| {
                Some(Example {
                    net: example.net.settled()?,
                    ..example
                })
            })
            .collect();
        settled.sort_by_key(|example| example.at_ms);
        settled
    }

    pub(crate) fn patterns(&self) -> BTreeMap<Pattern, Vec<Demonstration>> {
        let mut patterns: BTreeMap<_, Vec<_>> = BTreeMap::new();
        for example in self.examples().into_iter().rev() {
            let pattern = Pattern {
                app: example.app.clone(),
                shape: example.net.shape(),
            };
            let examples = patterns.entry(pattern).or_default();
            if examples.len() < MIN_EXAMPLES {
                examples.push(example.into());
            }
        }
        for examples in patterns.values_mut() {
            examples.reverse();
        }
        patterns
    }

    pub(crate) fn recent(&self, most: usize) -> Vec<String> {
        let examples = self.examples();
        let skip = examples.len().saturating_sub(most);
        examples.iter().skip(skip).map(Example::describe).collect()
    }

    pub(crate) fn routines(&self) -> Vec<String> {
        let mut groups: BTreeMap<Pattern, Vec<Example>> = BTreeMap::new();
        for example in self.examples() {
            let pattern = Pattern {
                app: example.app.clone(),
                shape: example.net.shape(),
            };
            groups.entry(pattern).or_default().push(example);
        }
        groups
            .into_iter()
            .map(|(pattern, examples)| {
                let state = if examples.len() >= MIN_EXAMPLES {
                    "learned routine"
                } else {
                    "only one example so far"
                };
                format!(
                    "{state} · {} · {} · {}",
                    pattern.app,
                    pattern.title(),
                    describe(&examples)
                )
            })
            .collect()
    }

    pub fn learned(&self, landing: &Landing) -> Option<Learned> {
        let mut groups: Vec<(Shape, Vec<Example>)> = Vec::new();
        for example in self.examples() {
            if example.app != landing.app {
                continue;
            }
            let shape = example.net.shape();
            if !shape.fits(&landing.place) {
                continue;
            }
            match groups.iter_mut().find(|(seen, _)| *seen == shape) {
                Some((_, group)) => group.push(example),
                None => groups.push((shape, vec![example])),
            }
        }
        let mut ready = groups.into_iter().filter(|(_, group)| {
            group.len() >= MIN_EXAMPLES && group.iter().all(|e| e.item != landing.item)
        });
        let (Some((shape, mut examples)), None) = (ready.next(), ready.next()) else {
            return None;
        };
        let skip = examples.len().saturating_sub(MAX_EXAMPLES);
        examples.drain(..skip);
        Some(Learned {
            app: landing.app.clone(),
            shape,
            examples,
        })
    }
}

fn shared_fact(kind: &str) -> Value {
    json!({ FACT: kind })
}

fn agreed<'a>(values: impl IntoIterator<Item = &'a str>) -> Option<&'a str> {
    let mut values = values.into_iter();
    let first = values.next()?;
    values.all(|value| value == first).then_some(first)
}

fn fixed(value: &str) -> Value {
    json!({ "fixed": [value] })
}

type Cells = BTreeMap<String, Delta>;
type Fields = BTreeMap<String, (String, Delta)>;

struct Built {
    examples: Vec<Value>,
    values: Map<String, Value>,
    target: Value,
    complete: bool,
}

struct Choice {
    rule: Value,
    ambiguous: bool,
}

fn choose(candidates: Vec<(Value, String)>, latest: &str) -> Choice {
    let Some((rule, first)) = candidates.first() else {
        return Choice {
            rule: fixed(latest),
            ambiguous: false,
        };
    };
    Choice {
        rule: rule.clone(),
        ambiguous: candidates.iter().any(|(_, value)| value != first),
    }
}

fn describe(examples: &[Example]) -> String {
    examples
        .iter()
        .rev()
        .take(MAX_EXAMPLES)
        .rev()
        .map(|example| format!("{} ({})", example.item.as_str(), example.net.describe()))
        .collect::<Vec<_>>()
        .join("; ")
}

impl Learned {
    pub(crate) fn items(&self) -> Vec<&str> {
        self.examples
            .iter()
            .map(|example| example.item.as_str())
            .collect()
    }

    pub(crate) fn describe(&self) -> String {
        format!(
            "learned routine from {} examples: {}",
            self.examples.len(),
            describe(&self.examples)
        )
    }

    pub(crate) fn observation_ids(&self) -> impl Iterator<Item = Option<&str>> {
        self.examples
            .iter()
            .map(|example| example.observation_id.as_deref())
    }

    pub(crate) fn pattern(&self) -> Pattern {
        Pattern {
            app: self.app.clone(),
            shape: self.shape.clone(),
        }
    }

    pub fn app(&self) -> &str {
        &self.app
    }

    pub fn kind(&self) -> &'static str {
        match self.shape {
            Shape::Cells { .. } => "cells",
            Shape::Text { .. } => "text",
            Shape::File { .. } => "file",
        }
    }

    pub fn examples(&self) -> usize {
        self.examples.len()
    }

    pub(crate) fn reads_focus(&self) -> bool {
        matches!(self.shape, Shape::Text { .. })
    }

    pub(crate) fn evidence(&self) -> [String; 2] {
        let mut items = self
            .examples
            .iter()
            .rev()
            .take(2)
            .map(|example| example.item.as_str().to_owned());
        let last = items.next().unwrap_or_default();
        let before = items.next().unwrap_or_default();
        [before, last]
    }

    pub fn routine<D: Desk>(&self, item: &ItemKey, session: &str, desk: &mut D) -> Option<Routine> {
        Some(self.build(item.as_str(), session, desk)?.0)
    }

    pub(crate) fn build<D: Desk>(
        &self,
        item: &str,
        session: &str,
        desk: &mut D,
    ) -> Option<(Routine, u64)> {
        let Built {
            examples,
            values,
            target,
            complete,
        } = match &self.shape {
            Shape::Cells { table, columns } => self.cells(table, columns, item, desk)?,
            Shape::Text { labels } => self.text(labels, desk)?,
            Shape::File { from, to } => self.file(from, to, item, desk)?,
        };
        let routine = json!({
            "examples": examples,
            "current": {
                "item": item, "session": session, "focused": "slot-0", "complete": complete,
                "facts": shared_fact(self.kind()), "values": values,
                "slots": [{"item": item, "handle": "slot-0", "app": self.app, "target": target}],
            },
        });
        let revision = revision(&routine);
        Some((serde_json::from_value(routine).ok()?, revision))
    }

    fn change(&self, summary: &str, target: Value) -> Value {
        json!([{"app": self.app, "summary": summary, "target": target}])
    }

    fn cells<D: Desk>(
        &self,
        table: &str,
        columns: &[String],
        item: &str,
        desk: &mut D,
    ) -> Option<Built> {
        let grid = desk.table(&self.app, table).ok()?;
        let (header, rows) = grid.split_first()?;
        let row_of = |key: &str| {
            let mut found = rows
                .iter()
                .filter(|row| row.first().map(String::as_str) == Some(key));
            match (found.next(), found.next()) {
                (Some(row), None) => Some(row),
                _ => None,
            }
        };
        let current = row_of(item)?;
        let targets = columns
            .iter()
            .map(|column| position(header, column))
            .collect::<Option<Vec<_>>>()?;
        let facts: Vec<(usize, &String)> = header
            .iter()
            .enumerate()
            .filter(|(at, name)| {
                !blank(name) && !targets.contains(at) && position(header, name) == Some(*at)
            })
            .collect();
        let read = |row: &[String]| -> Map<String, Value> {
            facts
                .iter()
                .map(|(at, name)| {
                    let cell = row.get(*at).cloned().unwrap_or_default();
                    ((*name).clone(), Value::String(cell))
                })
                .collect()
        };
        let examples: Vec<(&Example, &Cells, Map<String, Value>)> = self
            .examples
            .iter()
            .filter_map(|example| {
                let Net::Cells { cells, .. } = &example.net else {
                    return None;
                };
                Some((example, cells, read(row_of(example.item.as_str())?)))
            })
            .collect();
        let now = read(current);
        let mut ambiguous = false;
        let mut slots = Vec::with_capacity(columns.len());
        for (column, at) in columns.iter().zip(&targets) {
            let after = |cells: &Cells| cells[column].after.clone();
            let mut candidates = Vec::new();
            if let Some(value) = agreed(
                examples
                    .iter()
                    .map(|(_, cells, _)| cells[column].after.as_str()),
            ) {
                candidates.push((fixed(value), value.to_owned()));
            }
            for (_, name) in &facts {
                let copies = !examples.is_empty()
                    && examples.iter().all(|(_, cells, values)| {
                        values.get(*name) == Some(&Value::String(after(cells)))
                    });
                if copies {
                    let value = now.get(*name).and_then(Value::as_str).unwrap_or_default();
                    candidates.push((json!({ "current": name }), value.to_owned()));
                }
            }
            let latest = examples
                .last()
                .map(|(_, cells, _)| after(cells))
                .unwrap_or_default();
            let choice = choose(candidates, &latest);
            ambiguous |= choice.ambiguous;
            let observed = current.get(*at).cloned().unwrap_or_default();
            slots.push(json!({"label": column, "observed": observed, "replace": observed, "rule": choice.rule}));
        }
        let json = examples
            .iter()
            .map(|(example, cells, values)| {
                let key = example.item.as_str();
                let values_json: Vec<Value> = columns
                    .iter()
                    .map(|column| {
                        let cell = &cells[column];
                        json!({"column": column, "value": cell.after, "before": cell.before})
                    })
                    .collect();
                json!({
                    "item": key, "facts": shared_fact("cells"), "values": values,
                    "changes": self.change("Fill", json!({"kind": "cells", "table": table, "row": key, "values": values_json})),
                })
            })
            .collect::<Vec<_>>();
        Some(Built {
            complete: !ambiguous && json.len() >= MIN_EXAMPLES,
            examples: json,
            values: now,
            target: json!({"kind": "cells", "table": table, "row": item, "columns": slots}),
        })
    }

    fn text<D: Desk>(&self, labels: &[String], desk: &mut D) -> Option<Built> {
        let read = desk.fields(&self.app).ok()?;
        let examples: Vec<(&Example, &Fields)> = self
            .examples
            .iter()
            .filter_map(|example| match &example.net {
                Net::Text { fields } => Some((example, fields)),
                _ => None,
            })
            .collect();
        let (_, latest) = examples.last()?;
        let mut inputs = Vec::with_capacity(labels.len());
        for key in labels {
            let label = &latest[key].0;
            let mut found = read.iter().filter(|slot| same_label(&slot.label, label));
            let (Some(slot), None) = (found.next(), found.next()) else {
                return None;
            };
            if slot.secure {
                return None;
            }
            let value = agreed(
                examples
                    .iter()
                    .map(|(_, fields)| fields[key].1.after.as_str()),
            )
            .unwrap_or(latest[key].1.after.as_str());
            inputs.push(json!({"label": label, "observed": slot.value, "replace": slot.value, "rule": fixed(value)}));
        }
        let json = examples
            .iter()
            .map(|(example, fields)| {
                let filled: Vec<Value> = labels
                    .iter()
                    .map(|key| {
                        let (_, value) = &fields[key];
                        json!({"label": latest[key].0, "value": value.after, "before": value.before})
                    })
                    .collect();
                json!({
                    "item": example.item.as_str(), "facts": shared_fact("text"),
                    "changes": self.change("Fill", json!({"kind": "text", "fields": filled})),
                })
            })
            .collect::<Vec<_>>();
        let focus = inputs.first()?["label"].clone();
        Some(Built {
            examples: json,
            values: Map::new(),
            target: json!({"kind": "text", "focus": focus, "fields": inputs}),
            complete: true,
        })
    }

    fn file<D: Desk>(&self, from: &str, to: &str, item: &str, desk: &mut D) -> Option<Built> {
        let key = ItemKey::from(item);
        let listing = desk.folder(&self.app, from).ok()?;
        let mut found = listing.iter().filter(|name| stem_names(name, &key));
        let (Some(name), None) = (found.next(), found.next()) else {
            return None;
        };
        let available: Vec<&str> = desk
            .folder(&self.app, to)
            .is_ok()
            .then_some(to)
            .into_iter()
            .collect();
        let json = self
            .examples
            .iter()
            .filter_map(|example| match &example.net {
                Net::File { name, from, to } => Some(json!({
                    "item": example.item.as_str(), "facts": shared_fact("file"),
                    "changes": self.change("Move file", json!({"kind": "file", "name": name, "from": from, "to": to})),
                })),
                _ => None,
            })
            .collect::<Vec<_>>();
        Some(Built {
            examples: json,
            values: Map::new(),
            target: json!({"kind": "file", "name": name, "from": from, "available": available}),
            complete: true,
        })
    }
}
