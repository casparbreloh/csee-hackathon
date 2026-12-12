mod learning_trace;

use self::learning_trace::LearningTrace;
use crate::{
    Applied, Change, Executed, Matcher, OfferExit, Outcome, Prepared, Routine, RoutineOffer,
    Target, Trace, inventory,
    learn::{self, ItemKey, Landing, Learned, ObservedEdit, Place},
    memory::{self, Memory, Origin, Recalled, Rule as Remembered},
    request::{self, Focus, Heard, Held, Intent, Reads, Request},
    text::Slot,
    text::same_label,
    trace::{Details, Measurement},
};
use carry_observation::{
    changes::{ChangeEvent, Presence, Spot},
    event_workflow::{SignalValue, Workflow},
    live_source::{
        Captured, INVENTORY_RECOUNT, RecountEvidence, RecountPermit, Trigger, WatchConfig,
        inventory_recount,
    },
    request_profiles::RequestProfiles,
};
use carry_trace::{
    Attempt, Emitter, Fact, Producer, Reason, ResultKind, Source as CandidateSource,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{HashSet, VecDeque, hash_map::DefaultHasher},
    hash::{Hash, Hasher},
    io,
    path::{Path, PathBuf},
    sync::{Arc, Weak},
};

const REMEMBERED: usize = 256;
const LEARNED: &str = "learned";
const RECALLED: &str = "memory";
const REQUESTED: &str = "request";
const REQUEST_MS: u64 = 60_000;
const ASKED: &str = "question";
const DECISIONS: usize = 6;
const RECENT: usize = 20;
const CONTEXT_BYTES: usize = 9_000;
const CHAT_TURNS: usize = 6;
const ABOUT: &str = "about Carry:
Carry is a macOS assistant in the notch. It notices repeated edits in Numbers tables, form fields and Finder file moves.
After 2 matching examples it offers the next one as a ghost: a constant value, a copy from another column, or a folder move. Tab (⇥) applies it, Esc dismisses it. It stays quiet when unsure.
Commands: \"set these to X\" sets the selected rows; \"no, X\" corrects a suggestion; \"remember: …\" keeps a rule; \"never suggest …\" blocks a value; \"what do you remember?\" lists the rules; \"why?\" explains a decision.
\"Carry, do: …\" or \"do: …\" runs a task in a background VM on copies of the files, shows the changes for Tab, and pauses for Approve before Send, Delete or Pay.
Hold right ⌥ to talk; tap it to open or close the chat.";
const LANDING_MS: u64 = 30_000;
const ECHO_MS: u64 = 60_000;

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoutineTemplate {
    schema_version: u32,
    workflow_id: String,
    history: History,
    slots: Vec<SlotTemplate>,
    #[serde(default)]
    model: bool,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct History {
    app: String,
    table: String,
    facts: Vec<String>,
    #[serde(default)]
    values: Vec<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum SlotTemplate {
    Cells {
        app: String,
        columns: Vec<ColumnTemplate>,
    },
    Text {
        app: String,
        fields: Vec<FieldTemplate>,
    },
    File {
        app: String,
        from: String,
        extension: String,
        to: String,
        destinations: Vec<String>,
    },
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ColumnTemplate {
    column: String,
    rule: Rule,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct FieldTemplate {
    label: String,
    column: String,
    rule: Rule,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum Rule {
    Current(String),
    Fixed(Vec<String>),
    Fallback { fact: String, allowed: Vec<String> },
}

pub trait Desk {
    type Error;
    fn frontmost(&mut self, app: &str) -> bool;
    fn table(&mut self, app: &str, table: &str) -> Result<Vec<Vec<String>>, Self::Error>;
    fn recount_table(
        &mut self,
        _document: &str,
        _table: &str,
        _item: &str,
    ) -> Option<Vec<Vec<String>>> {
        None
    }
    fn fields(&mut self, app: &str) -> Result<Vec<Slot>, Self::Error>;
    fn folder(&mut self, app: &str, folder: &str) -> Result<Vec<String>, Self::Error>;
    fn folders(&mut self, _app: &str, _folder: &str) -> Result<Vec<String>, Self::Error> {
        Ok(Vec::new())
    }
}

impl SlotTemplate {
    fn app(&self) -> &str {
        match self {
            Self::Cells { app, .. } | Self::Text { app, .. } | Self::File { app, .. } => app,
        }
    }

    fn columns(&self) -> Vec<&str> {
        match self {
            Self::Cells { columns, .. } => columns.iter().map(|c| c.column.as_str()).collect(),
            Self::Text { fields, .. } => fields.iter().map(|f| f.column.as_str()).collect(),
            Self::File { to, .. } => vec![to.as_str()],
        }
    }

    fn example(&self, table: &str, item: &str, cell: impl Fn(&str) -> String) -> Value {
        let target = match self {
            Self::Cells { columns, .. } => json!({
                "kind": "cells", "table": table, "row": item,
                "values": columns.iter().map(|c| json!({"column": c.column, "value": cell(&c.column)})).collect::<Vec<_>>(),
            }),
            Self::Text { fields, .. } => json!({
                "kind": "text",
                "fields": fields.iter().map(|f| json!({"label": f.label, "value": cell(&f.column)})).collect::<Vec<_>>(),
            }),
            Self::File {
                from,
                extension,
                to,
                ..
            } => json!({
                "kind": "file", "name": format!("{item}.{extension}"), "from": from, "to": cell(to),
            }),
        };
        json!({"app": self.app(), "summary": "Fill", "target": target})
    }

    fn current<D: Desk>(
        &self,
        table: &str,
        item: &str,
        cell: impl Fn(&str) -> String,
        desk: &mut D,
    ) -> Option<Value> {
        Some(match self {
            Self::Cells { columns, .. } => json!({
                "kind": "cells", "table": table, "row": item,
                "columns": columns.iter().map(|c| {
                    let observed = cell(&c.column);
                    json!({"label": c.column, "observed": observed, "replace": observed, "rule": c.rule})
                }).collect::<Vec<_>>(),
            }),
            Self::Text { app, fields } => {
                let read = desk.fields(app).ok()?;
                let mut inputs = Vec::with_capacity(fields.len());
                for field in fields {
                    let mut found = read
                        .iter()
                        .filter(|slot| same_label(&slot.label, &field.label));
                    let (Some(slot), None) = (found.next(), found.next()) else {
                        return None;
                    };
                    if slot.secure {
                        return None;
                    }
                    inputs.push(json!({
                        "label": field.label, "observed": slot.value, "replace": slot.value, "rule": field.rule,
                    }));
                }
                json!({"kind": "text", "focus": fields.first()?.label, "fields": inputs})
            }
            Self::File {
                app,
                from,
                extension,
                destinations,
                ..
            } => {
                let name = format!("{item}.{extension}");
                if !desk.folder(app, from).ok()?.contains(&name) {
                    return None;
                }
                let available = destinations
                    .iter()
                    .filter(|folder| *folder != from && desk.folder(app, folder).is_ok())
                    .collect::<Vec<_>>();
                if available.is_empty() {
                    return None;
                }
                json!({"kind": "file", "name": name, "from": from, "available": available})
            }
        })
    }
}

pub(crate) fn position(header: &[String], name: &str) -> Option<usize> {
    let mut found = header
        .iter()
        .enumerate()
        .filter(|(_, cell)| cell.trim() == name.trim());
    match (found.next(), found.next()) {
        (Some((index, _)), None) => Some(index),
        _ => None,
    }
}

impl RoutineTemplate {
    pub fn from_json(bytes: &[u8]) -> serde_json::Result<Self> {
        use serde::de::Error;
        let template: Self = serde_json::from_slice(bytes)?;
        if template.schema_version != 1 {
            return Err(serde_json::Error::custom(
                "unsupported routine template schema_version",
            ));
        }
        if template.workflow_id.trim().is_empty()
            || template.slots.is_empty()
            || template.history.facts.is_empty()
            || template.slots.iter().any(|slot| match slot {
                SlotTemplate::Cells { columns, .. } => columns.is_empty(),
                SlotTemplate::Text { fields, .. } => fields.is_empty(),
                SlotTemplate::File { destinations, .. } => destinations.is_empty(),
            })
        {
            return Err(serde_json::Error::custom(
                "a routine template needs a workflow_id, facts and at least one filled slot",
            ));
        }
        Ok(template)
    }

    pub fn workflow_id(&self) -> &str {
        &self.workflow_id
    }

    pub fn anchor(&self) -> &str {
        self.slots.first().map_or("", SlotTemplate::app)
    }

    pub fn routine<D: Desk>(&self, item: &str, desk: &mut D) -> Option<Routine> {
        self.build(item, &self.workflow_id, desk)
            .map(|(routine, _)| routine)
    }

    pub fn pending<D: Desk>(&self, desk: &mut D) -> Result<Vec<String>, D::Error> {
        let grid = desk.table(&self.history.app, &self.history.table)?;
        let Some((header, rows)) = grid.split_first() else {
            return Ok(Vec::new());
        };
        let at = |names: Vec<&str>| -> Option<Vec<usize>> {
            names
                .into_iter()
                .map(|name| position(header, name))
                .collect()
        };
        let (Some(facts), Some(targets)) = (
            at(self.history.facts.iter().map(String::as_str).collect()),
            at(self.slots.iter().flat_map(SlotTemplate::columns).collect()),
        ) else {
            return Ok(Vec::new());
        };
        let filled =
            |row: &[String], at: usize| row.get(at).is_some_and(|value| !value.trim().is_empty());
        Ok(rows
            .iter()
            .filter(|row| {
                row.first().is_some_and(|key| !key.trim().is_empty())
                    && facts.iter().all(|&at| filled(row, at))
                    && targets.iter().any(|&at| !filled(row, at))
            })
            .map(|row| row[0].clone())
            .collect())
    }

    fn reads_focus(&self) -> bool {
        self.slots
            .iter()
            .any(|slot| matches!(slot, SlotTemplate::Text { .. }))
    }

    fn build<D: Desk>(&self, item: &str, session: &str, desk: &mut D) -> Option<(Routine, u64)> {
        let History {
            app,
            table,
            facts,
            values,
        } = &self.history;
        let grid = desk.table(app, table).ok()?;
        let (header, rows) = grid.split_first()?;
        let named = |names: &[&str]| -> Option<Vec<(String, usize)>> {
            names
                .iter()
                .map(|name| Some(((*name).to_owned(), position(header, name)?)))
                .collect()
        };
        let facts = named(&facts.iter().map(String::as_str).collect::<Vec<_>>())?;
        let values = named(&values.iter().map(String::as_str).collect::<Vec<_>>())?;
        let targets = named(
            &self
                .slots
                .iter()
                .flat_map(SlotTemplate::columns)
                .collect::<Vec<_>>(),
        )?;
        let text = |row: &[String], at: usize| row.get(at).cloned().unwrap_or_default();
        let map = |row: &[String], names: &[(String, usize)]| -> serde_json::Map<String, Value> {
            names
                .iter()
                .map(|(name, at)| (name.clone(), Value::String(text(row, *at))))
                .collect()
        };
        let mut current = rows
            .iter()
            .filter(|row| row.first().map(String::as_str) == Some(item));
        let (Some(row), None) = (current.next(), current.next()) else {
            return None;
        };
        let lookup = |row: &[String], name: &str| {
            position(header, name).map_or_else(String::new, |at| text(row, at))
        };
        let examples = rows
            .iter()
            .filter(|other| {
                other.first().is_some_and(|key| key != item && !key.trim().is_empty())
                    && facts
                        .iter()
                        .chain(&targets)
                        .all(|(_, at)| !text(other, *at).trim().is_empty())
            })
            .map(|other| {
                let key = text(other, 0);
                json!({
                    "item": key,
                    "facts": map(other, &facts),
                    "values": map(other, &values),
                    "changes": self.slots.iter().map(|slot| slot.example(table, &key, |name| lookup(other, name))).collect::<Vec<_>>(),
                })
            })
            .collect::<Vec<_>>();
        let slots = self
            .slots
            .iter()
            .enumerate()
            .map(|(index, slot)| {
                Some(json!({
                    "item": item,
                    "handle": format!("slot-{index}"),
                    "app": slot.app(),
                    "target": slot.current(table, item, |name| lookup(row, name), desk)?,
                }))
            })
            .collect::<Option<Vec<_>>>()?;
        let routine = json!({
            "examples": examples,
            "current": {
                "item": item, "session": session, "focused": "slot-0", "complete": true,
                "facts": map(row, &facts), "values": map(row, &values), "slots": slots,
            },
        });
        Some((serde_json::from_value(routine).ok()?, revision(row)))
    }
}

#[derive(Clone)]
struct Recall {
    app: String,
    at: Spot,
    fallback: Option<Learned>,
}

#[derive(Clone)]
struct Asked {
    transcript: String,
    focus: Option<Focus>,
    session_id: String,
    at_ms: u64,
}

#[derive(Clone)]
enum Source {
    Workflow(RoutineTemplate),
    Recount(RecountEvidence, RecountPermit),
    Learned(Learned),
    Request(Box<Request>),
    Recall(Box<Recall>),
    Question(Box<Asked>),
}

impl Source {
    fn anchor(&self) -> &str {
        match self {
            Self::Workflow(template) => template.anchor(),
            Self::Recount(..) => inventory::APP,
            Self::Learned(learned) => learned.app(),
            Self::Request(request) => request.focus.app().unwrap_or_default(),
            Self::Recall(recall) => &recall.app,
            Self::Question(asked) => asked
                .focus
                .as_ref()
                .and_then(Focus::app)
                .unwrap_or_default(),
        }
    }

    fn explicit(&self) -> bool {
        matches!(self, Self::Request(_) | Self::Question(_))
    }

    fn describe(&self) -> String {
        match self {
            Self::Workflow(template) => format!("workflow template {}", template.workflow_id()),
            Self::Recount(..) => "Inventory Recount workflow".into(),
            Self::Learned(learned) => learned.describe(),
            Self::Request(request) => format!("you asked: {}", request.transcript),
            Self::Recall(recall) => recall.fallback.as_ref().map_or_else(
                || "memory rules".to_owned(),
                |learned| format!("memory rules, else {}", learned.describe()),
            ),
            Self::Question(asked) => format!("you asked: {}", asked.transcript),
        }
    }

    fn reads_focus(&self) -> bool {
        match self {
            Self::Workflow(template) => template.reads_focus(),
            Self::Learned(learned) => learned.reads_focus(),
            Self::Request(_) | Self::Recount(..) => true,
            Self::Question(_) => false,
            Self::Recall(recall) => {
                matches!(recall.at, Spot::Field { .. })
                    || recall.fallback.as_ref().is_some_and(Learned::reads_focus)
            }
        }
    }

    fn model(&self) -> bool {
        match self {
            Self::Workflow(template) => template.model,
            Self::Learned(_) | Self::Recall(_) | Self::Recount(..) => false,
            Self::Request(_) | Self::Question(_) => true,
        }
    }

    fn learns(&self) -> bool {
        matches!(self, Self::Learned(_) | Self::Recall(_))
    }

    fn observation_current(&self) -> bool {
        match self {
            Self::Recount(_, permit) => permit.current(),
            _ => true,
        }
    }

    fn build<D: Desk>(&self, item: &str, session: &str, desk: &mut D) -> Option<(Routine, u64)> {
        match self {
            Self::Workflow(template) => template.build(item, session, desk),
            Self::Learned(learned) => learned.build(item, session, desk),
            Self::Recall(recall) => recall.fallback.as_ref()?.build(item, session, desk),
            Self::Request(_) | Self::Question(_) | Self::Recount(..) => None,
        }
    }

    fn fresh<D: Desk>(&self, item: &str, session: &str, desk: &mut D) -> Option<Routine> {
        Some(self.build(item, session, desk)?.0)
    }
}

enum Fresh {
    Routine(Option<Routine>),
    Request(bool),
}

impl Fresh {
    fn read(&self) -> bool {
        match self {
            Self::Routine(current) => current.is_some(),
            Self::Request(held) => *held,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Evidence {
    pub workflow_id: String,
    pub session_id: String,
    pub cursor: u64,
    pub evidence_event_ids: [String; 2],
}

struct Identity {
    item: String,
    session: String,
    at_ms: u64,
}

impl Identity {
    fn keeps(&self, incoming: &Self) -> bool {
        self.at_ms > incoming.at_ms
            || (self.session == incoming.session && self.item == incoming.item)
    }

    fn at(presence: &Presence) -> Option<Self> {
        let item = match &presence.at {
            Spot::Row { row_key, .. } => row_key.clone(),
            Spot::Field { .. } => presence
                .window
                .as_ref()
                .filter(|w| !w.trim().is_empty())?
                .clone(),
            Spot::File { name, .. } => learn::stem(name)?,
        };
        Some(Self {
            item,
            session: presence.session_id.clone(),
            at_ms: presence.at_ms,
        })
    }
}

#[derive(Clone, Hash, PartialEq, Eq)]
struct Key {
    item: String,
    session: String,
    revision: u64,
}

struct Pending {
    attempt: Option<Attempt>,
    held: Option<Reason>,
    source: Source,
    identity: Identity,
    evidence: Evidence,
    deadline_ms: u64,
    tried: bool,
}

struct Context {
    attempt: Option<Attempt>,
    generation: u64,
    source: Source,
    identity: Identity,
    evidence: Evidence,
    deadline_ms: u64,
}

impl Context {
    fn retirement(&self, generation: u64, now_ms: u64) -> Option<OfferExit> {
        if self.generation != generation {
            Some(OfferExit::Superseded)
        } else if !self.source.observation_current() {
            Some(OfferExit::ContextChanged)
        } else if now_ms > self.deadline_ms {
            Some(OfferExit::TimedOut)
        } else {
            None
        }
    }

    fn valid(&self, generation: u64, now_ms: u64) -> bool {
        self.retirement(generation, now_ms).is_none()
    }
}

type Explaining = (String, Option<Focus>, String, Option<Vec<u8>>);

enum Work {
    Build(Routine),
    Recount(Change),
    Hear(Box<(Request, Reads, String, Option<Vec<u8>>)>),
    Recall(Vec<Change>, Vec<Remembered>),
    Prepared(Box<(Bound, Trace)>),
    Explain(Box<Explaining>),
}

fn bound(focus: &Focus, heard: Heard) -> (Option<String>, Option<Bound>, Option<String>) {
    let Heard { reply, intent } = heard;
    match intent {
        Intent::Remember { rule } => (reply, Some(Bound::Rule(Box::new(rule))), None),
        Intent::Reply { text } => (reply.or(Some(text)), None, None),
        Intent::Operate { goal } => (reply, None, Some(goal)),
        intent => (
            reply,
            request::changes(focus, &intent).map(Bound::Request),
            None,
        ),
    }
}

enum Bound {
    Routine(Box<Prepared>),
    Request(Vec<Change>),
    Recall(Vec<Change>, Vec<Remembered>),
    Rule(Box<Remembered>),
}

enum Hold {
    Routine(Box<RoutineOffer>),
    Request(Held),
    Recall(Held, Vec<Remembered>),
    Rule(Box<Remembered>, Held),
}

pub struct Ready {
    context: Arc<Context>,
    key: Key,
    work: Work,
}

impl Ready {
    pub fn explicit(&self) -> bool {
        self.context.source.explicit()
    }
}

#[derive(Serialize)]
pub struct DecisionCheckpoint {
    attempt_id: Option<u64>,
    agent_trace_id: String,
    matcher: String,
    identity: Vec<String>,
    context: Value,
    outcome: DecisionOutcome,
    decision_ms: f64,
    model_called: bool,
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum DecisionOutcome {
    Offer {
        source_id: String,
        changes: Vec<Change>,
    },
    Wait,
    Error {
        message: String,
    },
}

pub struct Decided {
    context: Arc<Context>,
    key: Key,
    prepared: Option<Bound>,
    trace: Option<Trace>,
    reply: Option<String>,
    goal: Option<String>,
}

struct Warm {
    context: Arc<Context>,
    key: Key,
    prepared: Bound,
    trace: Trace,
}

pub struct Staged {
    key: Key,
    offered: Offered,
}

impl Staged {
    pub fn changes(&self) -> &[Change] {
        self.offered.changes()
    }

    pub fn explicit(&self) -> bool {
        self.offered.explicit()
    }

    pub fn recount_document(&self) -> Option<&str> {
        match &self.offered.context.source {
            Source::Recount(evidence, _) => Some(&evidence.document),
            _ => None,
        }
    }

    pub fn unavailable(self) {
        self.offered
            .presentation(carry_trace::Presentation::Unavailable);
        self.offered.end(OfferExit::Superseded);
    }

    pub fn rule(&self) -> Option<&Remembered> {
        self.offered.rule()
    }
}

pub struct Offered {
    context: Arc<Context>,
    offer: Hold,
    trace: Trace,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Declined {
    Changed,
    Unread,
}

impl Hold {
    fn end(self, exit: OfferExit) {
        match self {
            Self::Routine(offer) => offer.end(exit),
            Self::Request(held) | Self::Recall(held, _) | Self::Rule(_, held) => held.end(exit),
        }
    }
}

impl Offered {
    pub fn changes(&self) -> &[Change] {
        match &self.offer {
            Hold::Routine(offer) => offer.changes(),
            Hold::Request(held) | Hold::Recall(held, _) | Hold::Rule(_, held) => held.changes(),
        }
    }

    pub fn rule(&self) -> Option<&Remembered> {
        match &self.offer {
            Hold::Rule(rule, _) => Some(rule),
            _ => None,
        }
    }

    pub fn runs(&self) -> usize {
        match &self.offer {
            Hold::Routine(offer) => offer.runs(),
            _ => 0,
        }
    }

    pub fn app(&self) -> &str {
        self.context.source.anchor()
    }

    pub fn explicit(&self) -> bool {
        self.context.source.explicit()
    }

    pub fn trace_id(&self) -> &str {
        self.trace.id()
    }

    pub fn can_correct(&self) -> bool {
        !matches!(self.context.source, Source::Recount(..))
    }

    pub fn presentation(&self, action: carry_trace::Presentation) {
        if let Some(attempt) = &self.context.attempt {
            attempt.emit(
                Emitter::Desktop,
                Fact::Presentation { action },
                Some(self.trace.id()),
            );
        }
    }

    pub fn end(self, exit: OfferExit) -> Trace {
        self.offer.end(exit);
        self.trace
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Noticed {
    Recorded,
    Own,
    Rejected,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Mark {
    Cell {
        table: String,
        row: String,
        column: String,
        before: Option<String>,
        after: String,
    },
    Field {
        label: String,
        before: Option<String>,
        after: String,
    },
    File {
        name: String,
        from: String,
        to: String,
    },
}

#[derive(Clone, Debug)]
struct Echo {
    app: String,
    mark: Mark,
    from_ms: u64,
}

fn same_before(mark: &Option<String>, seen: &Option<String>) -> bool {
    mark.as_ref()
        .is_none_or(|before| before.as_str() == seen.as_deref().unwrap_or_default())
}

impl Echo {
    fn of(change: &Change, at_ms: u64) -> Vec<Self> {
        let marks: Vec<Mark> = match &change.target {
            Target::Cells { table, row, values } => values
                .iter()
                .map(|cell| Mark::Cell {
                    table: table.clone(),
                    row: row.clone(),
                    column: cell.column.clone(),
                    before: cell.before.clone(),
                    after: cell.value.clone(),
                })
                .collect(),
            Target::Text { fields } => fields
                .iter()
                .map(|field| Mark::Field {
                    label: field.label.clone(),
                    before: field.before.clone(),
                    after: field.value.clone(),
                })
                .collect(),
            Target::File { name, from, to } => vec![Mark::File {
                name: name.clone(),
                from: from.clone(),
                to: to.clone(),
            }],
        };
        marks
            .into_iter()
            .map(|mark| Self {
                app: change.app.clone(),
                mark,
                from_ms: at_ms,
            })
            .collect()
    }

    fn matches(&self, edit: &ObservedEdit) -> bool {
        if edit.app != self.app
            || edit.at_ms < self.from_ms
            || edit.at_ms > self.from_ms.saturating_add(ECHO_MS)
        {
            return false;
        }
        match (&self.mark, &edit.target) {
            (
                Mark::Cell {
                    table,
                    row,
                    column,
                    before,
                    after,
                },
                Target::Cells {
                    table: seen,
                    row: at,
                    values,
                },
            ) => {
                table == seen
                    && row == at
                    && values.iter().all(|cell| {
                        cell.column == *column
                            && cell.value == *after
                            && same_before(before, &cell.before)
                    })
            }
            (
                Mark::Field {
                    label,
                    before,
                    after,
                },
                Target::Text { fields },
            ) => fields.iter().all(|field| {
                same_label(&field.label, label)
                    && field.value == *after
                    && same_before(before, &field.before)
            }),
            (
                Mark::File { name, from, to },
                Target::File {
                    name: n,
                    from: f,
                    to: t,
                },
            ) => name == n && from == f && to == t,
            _ => false,
        }
    }
}

#[derive(Default)]
pub struct Coordinator {
    templates: Vec<RoutineTemplate>,
    inventory_recount: bool,
    pending: Option<Pending>,
    warm: Option<Warm>,
    in_flight: Weak<Context>,
    generation: u64,
    decided: HashSet<Key>,
    order: VecDeque<Key>,
    links: VecDeque<(String, Evidence)>,
    history: learn::History,
    learning_trace: Option<LearningTrace>,
    session: Option<String>,
    echoes: Vec<Echo>,
    memory: Memory,
    replied: Option<String>,
    operated: Option<String>,
    asked: Option<Asked>,
    decisions: VecDeque<(String, String)>,
    situation: Option<Situation>,
    sight: Option<Vec<u8>>,
    hint: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Situation {
    pub model: String,
    pub learning: bool,
    pub vm: String,
    pub active: bool,
    pub chat: Vec<String>,
    pub screen: String,
}

pub(crate) fn revision(value: &impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

fn names_item(trigger: &Trigger) -> bool {
    let item = &trigger.candidate.request_id;
    !item.trim().is_empty()
        && trigger.facts.iter().all(|fact| match &fact.value {
            Some(SignalValue::Text(value)) => value == item,
            _ => true,
        })
}

fn emit(attempt: Option<&Attempt>, fact: Fact, trace: Option<&Trace>) {
    if let Some(attempt) = attempt {
        attempt.emit(Emitter::Agent, fact, trace.map(Trace::id));
    }
}

impl Pending {
    fn hold(&mut self, reason: Reason) {
        if self.held != Some(reason) {
            emit(self.attempt.as_ref(), Fact::Held { reason }, None);
            self.held = Some(reason);
        }
    }
}

impl Coordinator {
    pub fn new(templates: Vec<RoutineTemplate>) -> Self {
        Self {
            templates,
            ..Self::default()
        }
    }

    pub fn with_trace(mut self, trace: Producer) -> Self {
        let mut learning_trace = LearningTrace::new(trace);
        learning_trace.update(&self.history);
        self.learning_trace = Some(learning_trace);
        self
    }

    pub fn with_memory(mut self, memory: Memory) -> Self {
        self.memory = memory;
        self
    }

    pub fn memory(&self) -> &Memory {
        &self.memory
    }

    pub fn memory_mut(&mut self) -> &mut Memory {
        &mut self.memory
    }

    pub fn observe(&mut self, trigger: Trigger) -> bool {
        let attempt = trigger.attempt().cloned();
        emit(
            attempt.as_ref(),
            Fact::Proposed {
                source: CandidateSource::Workflow,
            },
            None,
        );
        let source = self.trigger_source(&trigger);
        let (source, item) = match source {
            Ok(source) => source,
            Err(reason) => {
                emit(attempt.as_ref(), Fact::Dropped { reason }, None);
                return false;
            }
        };
        let identity = Identity {
            item,
            session: trigger.session_id.clone(),
            at_ms: trigger
                .facts
                .iter()
                .map(|fact| fact.observed_at_ms)
                .max()
                .unwrap_or_default(),
        };
        if self.keeps(&identity) {
            emit(
                attempt.as_ref(),
                Fact::Dropped {
                    reason: Reason::Duplicate,
                },
                None,
            );
            return true;
        }
        self.start(Pending {
            attempt,
            held: None,
            source,
            identity,
            evidence: Evidence {
                workflow_id: trigger.candidate.workflow_id,
                session_id: trigger.session_id,
                cursor: trigger.cursor,
                evidence_event_ids: trigger.candidate.evidence_event_ids,
            },
            deadline_ms: trigger.candidate.expires_at_ms,
            tried: false,
        });
        true
    }

    fn trigger_source(&self, trigger: &Trigger) -> Result<(Source, String), Reason> {
        if trigger.candidate.workflow_id == INVENTORY_RECOUNT {
            if !self.inventory_recount {
                return Err(Reason::NoTemplate);
            }
            let recount = trigger.recount.as_ref().ok_or(Reason::InvalidEvidence)?;
            let permit = trigger.recount_permit().ok_or(Reason::InvalidEvidence)?;
            if !permit.current() {
                return Err(Reason::Interrupted);
            }
            if inventory::discrepancy(recount).is_none() {
                return Err(Reason::NoOffer);
            }
            return Ok((
                Source::Recount(recount.clone(), permit.clone()),
                recount.row_key.clone(),
            ));
        }
        let template = self
            .templates
            .iter()
            .find(|template| template.workflow_id == trigger.candidate.workflow_id)
            .ok_or(Reason::NoTemplate)?;
        if !names_item(trigger) {
            return Err(Reason::InvalidEvidence);
        }
        Ok((
            Source::Workflow(template.clone()),
            trigger.candidate.request_id.clone(),
        ))
    }

    pub fn record(&mut self, edit: ObservedEdit) -> bool {
        self.record_at(edit, None)
    }

    fn record_at(&mut self, edit: ObservedEdit, observation_id: Option<&str>) -> bool {
        if !self.history.record_at(edit, observation_id) {
            return false;
        }
        if let Some(trace) = &mut self.learning_trace {
            trace.update(&self.history);
        }
        true
    }

    pub fn history(&self) -> &learn::History {
        &self.history
    }

    pub fn forget(&mut self) {
        self.history.clear();
        self.echoes.clear();
        if let Some(trace) = &mut self.learning_trace {
            trace.clear();
        }
    }

    fn session(&mut self, id: &str) {
        if self.session.as_deref() != Some(id) {
            if self.session.is_some() {
                self.forget();
            }
            self.session = Some(id.to_owned());
        }
    }

    pub fn notice(&mut self, change: &ChangeEvent) -> Noticed {
        self.notice_at(change, None)
    }

    pub fn notice_captured(&mut self, change: &Captured<ChangeEvent>) -> Noticed {
        self.notice_at(&change.value, change.observation_id.as_deref())
    }

    fn notice_at(&mut self, change: &ChangeEvent, observation_id: Option<&str>) -> Noticed {
        self.session(&change.session_id);
        let Some(edit) = ObservedEdit::from_change(change) else {
            return Noticed::Rejected;
        };
        if let Some(at) = self.echoes.iter().position(|echo| echo.matches(&edit)) {
            self.echoes.remove(at);
            return Noticed::Own;
        }
        if self.record_at(edit, observation_id) {
            Noticed::Recorded
        } else {
            Noticed::Rejected
        }
    }

    pub fn arrive<D: Desk>(&mut self, presence: &Presence, desk: &mut D) -> bool {
        self.arrive_at(presence, None, desk)
    }

    pub fn arrive_captured<D: Desk>(
        &mut self,
        presence: &Captured<Presence>,
        desk: &mut D,
    ) -> bool {
        self.arrive_at(&presence.value, presence.observation_id.as_deref(), desk)
    }

    fn arrive_at<D: Desk>(
        &mut self,
        presence: &Presence,
        observation_id: Option<&str>,
        desk: &mut D,
    ) -> bool {
        self.session(&presence.session_id);
        let app = presence.app.name.as_str();
        let Some(identity) = Identity::at(presence) else {
            return false;
        };
        self.leave(app, &identity);
        let place = match &presence.at {
            Spot::Row { table, .. } => Place::Table(table.clone()),
            Spot::File { folder, .. } => Place::Folder(folder.clone()),
            Spot::Field { .. } => {
                if !self.history.learns(app, "text") && !self.memory.forms(app) {
                    return false;
                }
                if self.keeps(&identity) {
                    return true;
                }
                let Ok(slots) = desk.fields(app) else {
                    return false;
                };
                Place::Form(
                    slots
                        .into_iter()
                        .filter(|slot| !slot.secure)
                        .map(|slot| slot.label)
                        .collect(),
                )
            }
        };
        let landing = Landing {
            app: app.to_owned(),
            place,
            item: ItemKey::new(identity.item),
            session_id: presence.session_id.clone(),
            at_ms: presence.at_ms,
            expires_at_ms: presence.at_ms.saturating_add(LANDING_MS),
        };
        if self.memory.covers(app, &presence.at) {
            return self.recall(landing, presence.at.clone());
        }
        self.land_at(landing, observation_id)
    }

    fn recall(&mut self, landing: Landing, at: Spot) -> bool {
        let identity = Identity {
            item: landing.item.as_str().to_owned(),
            session: landing.session_id.clone(),
            at_ms: landing.at_ms,
        };
        if self.keeps(&identity) {
            return true;
        }
        let fallback = self.history.learned(&landing);
        let evidence = Evidence {
            workflow_id: RECALLED.to_owned(),
            session_id: landing.session_id,
            cursor: landing.at_ms,
            evidence_event_ids: fallback
                .as_ref()
                .map_or_else(|| [String::new(), String::new()], Learned::evidence),
        };
        self.start(Pending {
            attempt: None,
            held: None,
            source: Source::Recall(Box::new(Recall {
                app: landing.app,
                at,
                fallback,
            })),
            identity,
            evidence,
            deadline_ms: landing.expires_at_ms,
            tried: false,
        });
        true
    }

    pub fn check_presence(&mut self, presence: &Presence) {
        if let Some(identity) = Identity::at(presence) {
            self.leave(&presence.app.name, &identity);
        }
    }

    fn leave(&mut self, app: &str, here: &Identity) {
        let left = |source: &Source, identity: &Identity| {
            (source.learns() || matches!(source, Source::Recount(..)))
                && source.anchor() == app
                && !identity.keeps(here)
        };
        if self
            .pending
            .as_ref()
            .is_some_and(|p| left(&p.source, &p.identity))
            || self.in_flight.upgrade().is_some_and(|context| {
                context.generation == self.generation && left(&context.source, &context.identity)
            })
        {
            self.interrupt();
        }
    }

    fn written<E>(&mut self, done: &Executed<E>, now_ms: u64) {
        for (change, applied) in done.changes.iter().zip(&done.applied) {
            if matches!(
                applied,
                Applied::Outcome(Outcome::Verified | Outcome::Unverified)
            ) {
                self.echoes.extend(Echo::of(change, now_ms));
            }
        }
        self.echoes
            .retain(|echo| echo.from_ms.saturating_add(ECHO_MS) >= now_ms);
        let excess = self.echoes.len().saturating_sub(REMEMBERED);
        self.echoes.drain(..excess);
    }

    pub fn land(&mut self, landing: Landing) -> bool {
        self.land_at(landing, None)
    }

    fn land_at(&mut self, landing: Landing, observation_id: Option<&str>) -> bool {
        let Some(learned) = self.history.learned(&landing) else {
            return false;
        };
        let identity = Identity {
            item: landing.item.as_str().to_owned(),
            session: landing.session_id.clone(),
            at_ms: landing.at_ms,
        };
        if self.keeps(&identity) {
            return true;
        }
        let evidence = Evidence {
            workflow_id: LEARNED.to_owned(),
            session_id: landing.session_id,
            cursor: landing.at_ms,
            evidence_event_ids: learned.evidence(),
        };
        let attempt = self
            .learning_trace
            .as_ref()
            .and_then(|trace| trace.matched(&learned, observation_id));
        self.start(Pending {
            attempt,
            held: None,
            source: Source::Learned(learned),
            identity,
            evidence,
            deadline_ms: landing.expires_at_ms,
            tried: false,
        });
        true
    }

    pub fn question(&mut self, transcript: &str, session_id: &str, at_ms: u64) -> bool {
        if !request::answers(transcript, true) {
            return false;
        }
        self.asked = Some(Asked {
            transcript: transcript.trim().to_owned(),
            focus: None,
            session_id: session_id.to_owned(),
            at_ms,
        });
        true
    }

    pub fn request(&mut self, request: Request) -> bool {
        if !request.valid() {
            return false;
        }
        if request::cancels(&request.transcript) {
            self.interrupt();
            return false;
        }
        if request::asks(&request.transcript) {
            self.asked = Some(Asked {
                transcript: request.transcript.trim().to_owned(),
                focus: Some(request.focus),
                session_id: request.session_id,
                at_ms: request.at_ms,
            });
            return true;
        }
        let correcting = request.correcting();
        let pending = Pending {
            attempt: None,
            held: None,
            identity: Identity {
                item: format!("{REQUESTED}-{}-{:x}", request.at_ms, request.revision()),
                session: request.session_id.clone(),
                at_ms: request.at_ms,
            },
            evidence: Evidence {
                workflow_id: REQUESTED.to_owned(),
                session_id: request.session_id.clone(),
                cursor: request.at_ms,
                evidence_event_ids: [String::new(), String::new()],
            },
            deadline_ms: request.at_ms.saturating_add(REQUEST_MS),
            source: Source::Request(Box::new(request)),
            tried: false,
        };
        if correcting {
            self.clear_waiting(Reason::Superseded);
            self.pending = Some(pending);
        } else {
            self.start(pending);
        }
        true
    }

    fn keeps(&self, identity: &Identity) -> bool {
        self.pending.as_ref().is_some_and(|pending| {
            pending.identity.keeps(identity) && pending.deadline_ms >= identity.at_ms
        }) || self.in_flight.upgrade().is_some_and(|context| {
            context.identity.keeps(identity) && context.valid(self.generation, identity.at_ms)
        })
    }

    fn start(&mut self, pending: Pending) {
        self.generation += 1;
        self.clear_waiting(Reason::Superseded);
        self.pending = Some(pending);
    }

    pub fn waiting(&self) -> Option<&str> {
        self.pending
            .as_ref()
            .map(|pending| pending.source.anchor())
            .or_else(|| self.warm.as_ref().map(|warm| warm.context.source.anchor()))
    }

    pub fn reply(&mut self) -> Option<String> {
        self.replied.take()
    }

    pub fn operate(&mut self) -> Option<String> {
        self.operated.take()
    }

    pub fn prepared(&self) -> bool {
        self.warm.is_some()
    }

    fn clear_waiting(&mut self, reason: Reason) {
        if let Some(pending) = self.pending.take() {
            emit(pending.attempt.as_ref(), Fact::Dropped { reason }, None);
        }
        if let Some(warm) = self.warm.take() {
            emit(
                warm.context.attempt.as_ref(),
                Fact::Dropped { reason },
                Some(&warm.trace),
            );
        }
    }

    pub fn interrupt(&mut self) {
        self.clear_waiting(Reason::Interrupted);
        self.in_flight = Weak::new();
        self.generation += 1;
    }

    pub fn evidence(&self, trace_id: &str) -> Option<&Evidence> {
        self.links
            .iter()
            .find(|(id, _)| id == trace_id)
            .map(|(_, evidence)| evidence)
    }

    pub fn due<D: Desk>(&mut self, desk: &mut D, now_ms: u64) -> Option<Ready> {
        if let Some(asked) = self.asked.take() {
            return Some(self.explaining(asked));
        }
        if let Some(warm) = &self.warm {
            if now_ms > warm.context.deadline_ms || warm.context.generation != self.generation {
                let reason = if now_ms > warm.context.deadline_ms {
                    Reason::Expired
                } else {
                    Reason::ContextChanged
                };
                emit(
                    warm.context.attempt.as_ref(),
                    Fact::Dropped { reason },
                    Some(&warm.trace),
                );
                self.warm = None;
            } else if !desk.frontmost(warm.context.source.anchor()) {
                return None;
            } else {
                let Warm {
                    context,
                    key,
                    prepared,
                    trace,
                } = self.warm.take()?;
                return Some(Ready {
                    context,
                    key,
                    work: Work::Prepared(Box::new((prepared, trace))),
                });
            }
        }
        let known = match self.pending.as_ref().map(|pending| &pending.source) {
            Some(Source::Request(request)) => self.known(Some(&request.focus)),
            _ => String::new(),
        };
        let pending = self.pending.as_mut()?;
        if now_ms > pending.deadline_ms {
            emit(
                pending.attempt.as_ref(),
                Fact::Dropped {
                    reason: Reason::Expired,
                },
                None,
            );
            self.pending = None;
            return None;
        }
        let source = &pending.source;
        if !source.observation_current() {
            emit(
                pending.attempt.as_ref(),
                Fact::Dropped {
                    reason: Reason::Interrupted,
                },
                None,
            );
            self.pending = None;
            return None;
        }
        if !desk.frontmost(source.anchor()) {
            if pending.tried || source.reads_focus() {
                pending.hold(Reason::AwaitingFocus);
                return None;
            }
            pending.tried = true;
        }
        let Identity { item, session, .. } = &pending.identity;
        let recalled = match source {
            Source::Recall(recall) => {
                let examples = recall
                    .fallback
                    .as_ref()
                    .map(Learned::items)
                    .unwrap_or_default();
                self.memory.recall(&recall.app, &recall.at, &examples, desk)
            }
            _ => Recalled::Nothing,
        };
        let (work, revision) = if let Source::Recount(evidence, _) = source {
            let Some(change) = inventory::change(evidence, desk) else {
                emit(
                    pending.attempt.as_ref(),
                    Fact::Dropped {
                        reason: Reason::ContextChanged,
                    },
                    None,
                );
                self.pending = None;
                return None;
            };
            (Work::Recount(change), revision(evidence))
        } else if let Source::Request(request) = source {
            let Some(reads) = Reads::take(&request.focus, desk) else {
                self.pending = None;
                return None;
            };
            let revision = request.revision();
            (
                Work::Hear(Box::new((
                    request.as_ref().clone(),
                    reads,
                    known,
                    self.sight.take(),
                ))),
                revision,
            )
        } else if let Recalled::Changes(changes, rules) = recalled {
            let revision = revision(&serde_json::to_string(&changes).unwrap_or_default());
            (Work::Recall(changes, rules), revision)
        } else if matches!(recalled, Recalled::Quiet | Recalled::Unmatched(_))
            || matches!(source, Source::Recall(recall) if recall.fallback.is_none())
        {
            let why = match &recalled {
                Recalled::Unmatched(rule) => Some(format!(
                    "memory rule {} does not hold for this row, and this row differs from the learned examples",
                    rule.describe()
                )),
                Recalled::Quiet => Some(
                    "memory rules conflict here, say never, or earlier rows that match went elsewhere"
                        .to_owned(),
                ),
                _ => None,
            };
            let app = source.anchor().to_owned();
            let line = why.map(|why| {
                format!(
                    "stayed quiet · {app} · item {item} · {why} · source: {}",
                    source.describe()
                )
            });
            if let Some(line) = line {
                self.decide_line(&app, line);
            }
            self.pending = None;
            return None;
        } else {
            let Some((routine, revision)) = source.build(item, session, desk) else {
                pending.hold(Reason::ContextUnavailable);
                return None;
            };
            (Work::Build(routine), revision)
        };
        let key = Key {
            item: item.clone(),
            session: session.clone(),
            revision,
        };
        let pending = self.pending.take()?;
        if self.decided.contains(&key) {
            emit(
                pending.attempt.as_ref(),
                Fact::Dropped {
                    reason: Reason::Duplicate,
                },
                None,
            );
            return None;
        }
        let context = Arc::new(Context {
            attempt: pending.attempt,
            generation: self.generation,
            source: pending.source,
            identity: pending.identity,
            evidence: pending.evidence,
            deadline_ms: pending.deadline_ms,
        });
        self.in_flight = Arc::downgrade(&context);
        Some(Ready { context, key, work })
    }

    pub async fn decide(ready: Ready, model: Option<Matcher<'_>>) -> Decided {
        Self::decide_inner(ready, model, None::<fn(DecisionCheckpoint)>).await
    }

    pub async fn decide_recording(
        ready: Ready,
        model: Option<Matcher<'_>>,
        record: impl FnMut(DecisionCheckpoint),
    ) -> Decided {
        Self::decide_inner(ready, model, Some(record)).await
    }

    async fn decide_inner(
        ready: Ready,
        model: Option<Matcher<'_>>,
        mut record: Option<impl FnMut(DecisionCheckpoint)>,
    ) -> Decided {
        let Ready { context, key, work } = ready;
        let mut reply = None;
        let mut goal = None;
        let (result, trace) = match work {
            Work::Prepared(warm) => {
                let (prepared, trace) = *warm;
                (Ok(Some(prepared)), trace)
            }
            Work::Hear(heard) => {
                let (request, reads, known, image) = *heard;
                let (heard, trace) =
                    request::hear_with(&request, &reads, &known, image.as_deref(), model).await;
                let (said, bound, asked) = bound(&request.focus, heard);
                reply = said;
                goal = asked;
                (Ok(bound), trace)
            }
            Work::Explain(asked) => {
                let (question, focus, known, image) = *asked;
                let (heard, trace) =
                    request::explain(&question, focus.as_ref(), &known, image.as_deref(), model)
                        .await;
                reply = heard.reply;
                if let Intent::Operate { goal: asked } = heard.intent {
                    goal = Some(asked);
                }
                (Ok(None), trace)
            }
            Work::Recall(changes, rules) => {
                let kinds = changes.iter().map(|change| change.target.kind()).collect();
                let trace = Measurement::start(rules.len()).finish("offer", Details::Memory(kinds));
                (Ok(Some(Bound::Recall(changes, rules))), trace)
            }
            Work::Recount(change) => {
                let trace = Measurement::start(0)
                    .finish("offer", Details::Routine(vec![change.target.kind()]));
                (Ok(Some(Bound::Request(vec![change]))), trace)
            }
            Work::Build(routine) => {
                emit(context.attempt.as_ref(), Fact::Preparing, None);
                let fallback = model
                    .filter(|m| context.source.model() && matches!(m, Matcher::Description { .. }));
                let input = record
                    .as_ref()
                    .and_then(|_| serde_json::to_value(&routine).ok());
                let (result, trace) =
                    Trace::prepare_with_fallback(Matcher::Identity, fallback, routine).await;
                if let (Some(record), Some(input)) = (&mut record, input) {
                    let (matcher, identity) = match fallback {
                        Some(Matcher::Description {
                            model, identity, ..
                        }) => (model, identity),
                        _ => ("identity", &[][..]),
                    };
                    record(DecisionCheckpoint {
                        attempt_id: context.attempt.as_ref().map(Attempt::id),
                        agent_trace_id: trace.id().into(),
                        matcher: matcher.into(),
                        identity: identity.iter().map(|key| (*key).into()).collect(),
                        context: input,
                        outcome: match &result {
                            Ok(Some(offer)) => DecisionOutcome::Offer {
                                source_id: offer.source_id.clone(),
                                changes: offer.changes().to_vec(),
                            },
                            Ok(None) => DecisionOutcome::Wait,
                            Err(error) => DecisionOutcome::Error {
                                message: error.to_string(),
                            },
                        },
                        decision_ms: trace.decision_ms(),
                        model_called: trace.model_called(),
                    });
                }
                match &result {
                    Ok(Some(_)) => emit(context.attempt.as_ref(), Fact::Prepared, Some(&trace)),
                    Ok(None) => {}
                    Err(_) => emit(
                        context.attempt.as_ref(),
                        Fact::Dropped {
                            reason: Reason::DecisionFailed,
                        },
                        Some(&trace),
                    ),
                }
                (
                    result.map(|prepared| prepared.map(|p| Bound::Routine(Box::new(p)))),
                    trace,
                )
            }
        };
        Decided {
            context,
            key,
            trace: result.is_ok().then_some(trace),
            prepared: result.ok().flatten(),
            reply,
            goal,
        }
    }

    fn remember(&mut self, key: Key) {
        if self.decided.insert(key.clone()) {
            self.order.push_back(key);
        }
        if self.order.len() > REMEMBERED
            && let Some(oldest) = self.order.pop_front()
        {
            self.decided.remove(&oldest);
        }
    }

    pub fn settle<D: Desk>(
        &mut self,
        decided: Decided,
        desk: &mut D,
        mut sync: impl FnMut(&mut Self) -> u64,
    ) -> Option<Staged> {
        let Decided {
            context,
            key,
            prepared,
            trace,
            reply,
            goal,
        } = decided;
        if context.generation == self.generation {
            self.replied = reply.map(|text| match self.hint.take() {
                Some(hint) => format!("{text} {hint}"),
                None => text,
            });
            self.operated = goal;
        }
        let now_ms = sync(self);
        let mut trace = trace?;
        let Some(prepared) = prepared else {
            if context.generation == self.generation && !context.source.explicit() {
                self.decided_quiet(&context, "no single consistent change to offer");
            }
            emit(
                context.attempt.as_ref(),
                Fact::Dropped {
                    reason: Reason::NoOffer,
                },
                Some(&trace),
            );
            if context.generation == self.generation {
                self.remember(key);
            }
            return None;
        };
        if context.generation != self.generation || now_ms > context.deadline_ms {
            let reason = if context.generation != self.generation {
                Reason::ContextChanged
            } else {
                Reason::Expired
            };
            emit(
                context.attempt.as_ref(),
                Fact::Dropped { reason },
                Some(&trace),
            );
            return None;
        }
        let anchor = context.source.anchor();
        if !desk.frontmost(anchor) {
            emit(
                context.attempt.as_ref(),
                Fact::Held {
                    reason: Reason::AwaitingFocus,
                },
                Some(&trace),
            );
            self.warm = Some(Warm {
                context,
                key,
                prepared,
                trace,
            });
            return None;
        }
        let Identity { item, session, .. } = &context.identity;
        let current = match &prepared {
            Bound::Routine(_) => Fresh::Routine(context.source.fresh(item, session, desk)),
            Bound::Request(changes) | Bound::Recall(changes, _) => {
                Fresh::Request(fresh_changes(&context.source, changes, desk) == Ok(true))
            }
            Bound::Rule(_) => Fresh::Request(true),
        };
        let lost_focus = current.read() && !desk.frontmost(anchor);
        let now_ms = sync(self);
        if !context.valid(self.generation, now_ms) {
            emit(
                context.attempt.as_ref(),
                Fact::Dropped {
                    reason: if now_ms > context.deadline_ms {
                        Reason::Expired
                    } else {
                        Reason::ContextChanged
                    },
                },
                Some(&trace),
            );
            return None;
        }
        if lost_focus {
            emit(
                context.attempt.as_ref(),
                Fact::Held {
                    reason: Reason::AwaitingFocus,
                },
                Some(&trace),
            );
            self.warm = Some(Warm {
                context,
                key,
                prepared,
                trace,
            });
            return None;
        }
        let offer = match (prepared, current) {
            (Bound::Routine(prepared), Fresh::Routine(current)) => {
                let reason = if current.is_some() {
                    Reason::ContextChanged
                } else {
                    Reason::ContextUnavailable
                };
                let Some(offer) = trace.confirm(*prepared, current) else {
                    emit(
                        context.attempt.as_ref(),
                        Fact::Dropped { reason },
                        Some(&trace),
                    );
                    return None;
                };
                if self.vetoes(offer.changes(), desk) {
                    self.decided_quiet(&context, "a memory rule says never for this change");
                    emit(
                        context.attempt.as_ref(),
                        Fact::Dropped {
                            reason: Reason::Superseded,
                        },
                        Some(&trace),
                    );
                    offer.end(OfferExit::Superseded);
                    self.remember(key);
                    return None;
                }
                Hold::Routine(Box::new(offer))
            }
            (Bound::Request(changes), Fresh::Request(true)) => {
                Hold::Request(Held::new(trace.resolution(), changes))
            }
            (Bound::Recall(changes, rules), Fresh::Request(true)) => {
                Hold::Recall(Held::new(trace.resolution(), changes), rules)
            }
            (Bound::Rule(rule), Fresh::Request(true)) => {
                Hold::Rule(rule, Held::new(trace.resolution(), Vec::new()))
            }
            _ => return None,
        };
        Some(Staged {
            key,
            offered: Offered {
                context,
                offer,
                trace,
            },
        })
    }

    fn current(
        &mut self,
        context: &Context,
        desk: &mut impl Desk,
        sync: impl FnOnce(&mut Self) -> u64,
    ) -> Option<u64> {
        let focused = desk.frontmost(context.source.anchor());
        let now_ms = sync(self);
        (focused && context.valid(self.generation, now_ms)).then_some(now_ms)
    }

    pub fn present(
        &mut self,
        staged: Staged,
        desk: &mut impl Desk,
        sync: impl FnOnce(&mut Self) -> u64,
    ) -> Option<Offered> {
        let Staged { key, offered } = staged;
        if self.current(&offered.context, desk, sync).is_none() {
            emit(
                offered.context.attempt.as_ref(),
                Fact::Dropped {
                    reason: Reason::ContextChanged,
                },
                Some(&offered.trace),
            );
            return None;
        }
        emit(
            offered.context.attempt.as_ref(),
            Fact::Ready {
                app: offered.app().to_owned(),
                effects: offered.changes().len(),
            },
            Some(&offered.trace),
        );
        self.remember(key);
        self.offered(&offered);
        if offered.explicit() {
            return Some(offered);
        }
        self.links.push_back((
            offered.trace_id().to_owned(),
            offered.context.evidence.clone(),
        ));
        if self.links.len() > REMEMBERED {
            self.links.pop_front();
        }
        Some(offered)
    }

    pub fn retirement(
        &mut self,
        offered: &Offered,
        sync: impl FnOnce(&mut Self) -> u64,
    ) -> Option<OfferExit> {
        let now_ms = sync(self);
        offered.context.retirement(self.generation, now_ms)
    }

    pub fn end(&mut self, offered: Offered, exit: OfferExit) -> Trace {
        if self.in_flight.ptr_eq(&Arc::downgrade(&offered.context)) {
            self.in_flight = Weak::new();
        }
        offered.end(exit)
    }

    fn decide_line(&mut self, app: &str, line: String) {
        self.decisions.retain(|(seen, _)| seen != app);
        self.decisions.push_back((app.to_owned(), line));
        if self.decisions.len() > DECISIONS {
            self.decisions.pop_front();
        }
    }

    fn decided_quiet(&mut self, context: &Context, why: &str) {
        let app = context.source.anchor().to_owned();
        let line = format!(
            "stayed quiet · {app} · item {} · {why} · source: {}",
            context.identity.item,
            context.source.describe()
        );
        self.decide_line(&app, line);
    }

    fn offered(&mut self, offered: &Offered) {
        let source = match &offered.offer {
            Hold::Recall(_, rules) => format!(
                "memory rules: {}",
                rules
                    .iter()
                    .map(Remembered::describe)
                    .collect::<Vec<_>>()
                    .join("; ")
            ),
            Hold::Rule(rule, _) => format!("you asked me to remember: {}", rule.describe()),
            _ => offered.context.source.describe(),
        };
        let app = offered.app().to_owned();
        let line = format!(
            "offered · {app} · item {} · would {} · source: {source}",
            offered.context.identity.item,
            offered
                .changes()
                .iter()
                .map(described)
                .collect::<Vec<_>>()
                .join("; ")
        );
        self.decide_line(&app, line);
    }

    fn explaining(&mut self, asked: Asked) -> Ready {
        let known = self.known(asked.focus.as_ref());
        let key = Key {
            item: format!("{ASKED}-{}", asked.at_ms),
            session: asked.session_id.clone(),
            revision: revision(&asked.transcript),
        };
        let context = Arc::new(Context {
            attempt: None,
            generation: self.generation,
            identity: Identity {
                item: key.item.clone(),
                session: asked.session_id.clone(),
                at_ms: asked.at_ms,
            },
            evidence: Evidence {
                workflow_id: ASKED.to_owned(),
                session_id: asked.session_id.clone(),
                cursor: asked.at_ms,
                evidence_event_ids: [String::new(), String::new()],
            },
            deadline_ms: asked.at_ms.saturating_add(REQUEST_MS),
            source: Source::Question(Box::new(asked.clone())),
        });
        Ready {
            context,
            key,
            work: Work::Explain(Box::new((
                asked.transcript,
                asked.focus,
                known,
                self.sight.take(),
            ))),
        }
    }

    pub fn situate(&mut self, situation: Situation) {
        self.situation = Some(situation);
    }

    pub fn see(&mut self, image: Option<Vec<u8>>, hint: Option<&str>) {
        self.sight = image;
        self.hint = hint.map(str::to_owned);
    }

    fn known(&self, focus: Option<&Focus>) -> String {
        let app = focus.and_then(Focus::app);
        let mut lines = vec![ABOUT.to_owned(), "status:".to_owned()];
        if let Some(situation) = &self.situation {
            let on = |yes: bool, word: &str, no: &str| if yes { word } else { no }.to_owned();
            lines.push(format!("model: {}", situation.model));
            lines.push(format!("learning: {}", on(situation.learning, "on", "off")));
            lines.push(format!("background VM: {}", situation.vm));
            lines.push(format!(
                "Carry is {}",
                on(situation.active, "active", "paused")
            ));
            if !situation.screen.is_empty() {
                lines.push(format!("screen: {}", situation.screen));
            }
        }
        lines.push(format!("memory rules: {}", self.memory.rules().len()));
        if let Some(situation) = &self.situation
            && !situation.chat.is_empty()
        {
            lines.push("chat, latest last:".to_owned());
            let skip = situation.chat.len().saturating_sub(CHAT_TURNS);
            lines.extend(situation.chat.iter().skip(skip).cloned());
        }
        lines.push(format!(
            "focus: {}",
            focus.map_or_else(|| "nothing selected".to_owned(), focused)
        ));
        lines.push("decisions, latest last:".to_owned());
        let (here, elsewhere): (Vec<_>, Vec<_>) = self
            .decisions
            .iter()
            .partition(|(seen, _)| Some(seen.as_str()) == app);
        lines.extend(
            elsewhere
                .into_iter()
                .chain(here)
                .map(|(_, line)| line.clone()),
        );
        if self.decisions.is_empty() {
            lines.push("none yet".to_owned());
        }
        lines.push("memory rules:".to_owned());
        lines.extend(self.memory.rules().iter().map(|kept| {
            let origin = match kept.source {
                Origin::Correct => "from your correction",
                Origin::Explicit => "you told me to remember",
                Origin::Learned => "learned from changes you accepted",
            };
            format!("{} · {origin}", kept.rule.describe())
        }));
        lines.push("routines:".to_owned());
        lines.extend(self.history.routines());
        lines.push("recent changes, latest last:".to_owned());
        lines.extend(self.history.recent(RECENT));
        let mut text = lines.join("\n");
        if text.len() > CONTEXT_BYTES {
            let mut end = CONTEXT_BYTES;
            while !text.is_char_boundary(end) {
                end -= 1;
            }
            text.truncate(end);
        }
        text
    }

    fn vetoes<D: Desk>(&self, changes: &[Change], desk: &mut D) -> bool {
        if self.memory.is_empty() {
            return false;
        }
        changes.iter().any(|change| {
            let grid = self
                .memory
                .reads(change)
                .and_then(|(app, table)| desk.table(&app, &table).ok());
            self.memory.objects(change, grid.as_deref())
        })
    }

    fn learn_from<D: Desk, E>(
        &mut self,
        changes: &[Change],
        done: &Executed<E>,
        origin: Origin,
        desk: &mut D,
        now_ms: u64,
    ) {
        if !verified(done) {
            return;
        }
        for change in changes {
            let grid = match &change.target {
                Target::Cells { table, .. } => desk.table(&change.app, table).ok(),
                _ => None,
            };
            for rule in memory::learned(change, grid.as_deref()) {
                self.memory.keep(rule, origin, now_ms);
            }
        }
    }

    pub fn confirm(
        &mut self,
        offered: Offered,
        now_ms: u64,
    ) -> (io::Result<Option<Remembered>>, Trace) {
        if self.in_flight.ptr_eq(&Arc::downgrade(&offered.context)) {
            self.in_flight = Weak::new();
        }
        let Offered { offer, trace, .. } = offered;
        let Hold::Rule(rule, held) = offer else {
            offer.end(OfferExit::ContextChanged);
            return (Ok(None), trace);
        };
        let kept = self
            .memory
            .remember((*rule).clone(), Origin::Explicit, now_ms)
            .map(|_| Some(*rule));
        if kept.is_ok() {
            held.accept_if(
                |_| Err::<Box<dyn crate::Adapter<Error = ()>>, ()>(()),
                &mut || true,
                None,
            );
        } else {
            held.end(OfferExit::RefreshError);
        }
        (kept, trace)
    }

    pub fn accept<'s, D: Desk, E: 's>(
        &mut self,
        offered: Offered,
        desk: &mut D,
        mut sync: impl FnMut(&mut Self) -> u64,
        adapter: impl FnMut(&Change) -> Result<Box<dyn crate::Adapter<Error = E> + 's>, E>,
    ) -> (Result<Executed<E>, Declined>, Trace) {
        let Offered {
            context,
            offer,
            trace,
        } = offered;
        let Some(now_ms) = self.current(&context, desk, &mut sync) else {
            emit(
                context.attempt.as_ref(),
                Fact::Acceptance {
                    result: ResultKind::Rejected,
                },
                Some(&trace),
            );
            offer.end(OfferExit::ContextChanged);
            return (Err(Declined::Changed), trace);
        };
        let (held, rules) = match offer {
            Hold::Routine(offer) => {
                let Identity { item, session, .. } = &context.identity;
                let current = context.source.fresh(item, session, desk);
                if self.current(&context, desk, &mut sync).is_none() {
                    emit(
                        context.attempt.as_ref(),
                        Fact::Acceptance {
                            result: ResultKind::Rejected,
                        },
                        Some(&trace),
                    );
                    offer.end(OfferExit::ContextChanged);
                    return (Err(Declined::Changed), trace);
                }
                let Some(current) = current else {
                    emit(
                        context.attempt.as_ref(),
                        Fact::Acceptance {
                            result: ResultKind::Error,
                        },
                        Some(&trace),
                    );
                    offer.end(OfferExit::RefreshError);
                    return (Err(Declined::Unread), trace);
                };
                let result = offer
                    .accept_if(
                        &current,
                        adapter,
                        &mut || self.current(&context, desk, &mut sync).is_some(),
                        context
                            .attempt
                            .as_ref()
                            .map(|attempt| (attempt, trace.id())),
                    )
                    .ok_or(Declined::Changed);
                if let Ok(done) = &result {
                    self.written(done, now_ms);
                    if context.source.learns() {
                        let changes = done.changes.clone();
                        self.learn_from(&changes, done, Origin::Learned, desk, now_ms);
                    }
                }
                return (result, trace);
            }
            Hold::Rule(_, held) => {
                held.end(OfferExit::ContextChanged);
                return (Err(Declined::Changed), trace);
            }
            Hold::Request(held) => (held, None),
            Hold::Recall(held, rules) => (held, Some(rules)),
        };
        let fresh = fresh_changes(&context.source, held.changes(), desk);
        let current = self.current(&context, desk, &mut sync).is_some();
        let result = match (current, fresh) {
            (false, _) | (true, Ok(false)) => ResultKind::Rejected,
            (true, Err(())) => ResultKind::Error,
            (true, Ok(true)) => ResultKind::Passed,
        };
        emit(
            context.attempt.as_ref(),
            Fact::Acceptance { result },
            Some(&trace),
        );
        if !current {
            held.end(OfferExit::ContextChanged);
            return (Err(Declined::Changed), trace);
        }
        let done = match fresh {
            Err(()) => {
                held.end(OfferExit::RefreshError);
                return (Err(Declined::Unread), trace);
            }
            Ok(false) => {
                held.end(OfferExit::ContextChanged);
                return (Err(Declined::Changed), trace);
            }
            Ok(true) => held.accept_if(
                adapter,
                &mut || self.current(&context, desk, &mut sync).is_some(),
                context
                    .attempt
                    .as_ref()
                    .map(|attempt| (attempt, trace.id())),
            ),
        };
        match (rules, &context.source) {
            (Some(rules), _) => {
                self.written(&done, now_ms);
                if verified(&done) {
                    self.memory.used(&rules);
                }
            }
            (None, Source::Recount(..)) => self.written(&done, now_ms),
            (None, Source::Request(request)) => {
                if let Focus::Suggestion { changes } = &request.focus {
                    let corrected: Vec<Change> = done
                        .changes
                        .iter()
                        .zip(changes)
                        .filter(|(after, before)| after != before)
                        .map(|(after, _)| after.clone())
                        .filter(|change| matches!(change.target, Target::Cells { .. }))
                        .collect();
                    self.learn_from(&corrected, &done, Origin::Correct, desk, now_ms);
                }
            }
            _ => {}
        }
        (Ok(done), trace)
    }
}

fn fresh_changes(source: &Source, changes: &[Change], desk: &mut impl Desk) -> Result<bool, ()> {
    if let Source::Recount(evidence, _) = source {
        Ok(inventory::change(evidence, desk).is_some_and(|change| changes == [change]))
    } else {
        request::fresh(changes, desk)
    }
}

fn focused(focus: &Focus) -> String {
    match focus {
        Focus::Table {
            app,
            table,
            rows,
            column,
            ..
        } => format!(
            "{app} · table {table} · rows {} · column {}",
            rows.join(", "),
            column.as_deref().unwrap_or("none")
        ),
        Focus::Form { app, field, .. } => format!(
            "{app} · form · field {}",
            field.as_deref().unwrap_or("none")
        ),
        Focus::Files { app, folder, names } => {
            format!("{app} · folder {folder} · files {}", names.join(", "))
        }
        Focus::Suggestion { changes } => format!(
            "the visible suggestion: {}",
            changes.iter().map(described).collect::<Vec<_>>().join("; ")
        ),
    }
}

fn described(change: &Change) -> String {
    match &change.target {
        Target::Cells { table, row, values } => format!(
            "set {} in {table} row {row}",
            values
                .iter()
                .map(|cell| format!("{} to {}", cell.column, cell.value))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        Target::Text { fields } => format!(
            "fill {}",
            fields
                .iter()
                .map(|field| format!("{} with {}", field.label, field.value))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        Target::File { name, from, to } => format!("move {name} from {from} to {to}"),
    }
}

fn verified<E>(done: &Executed<E>) -> bool {
    !done.applied.is_empty()
        && done
            .applied
            .iter()
            .all(|applied| matches!(applied, Applied::Outcome(Outcome::Verified)))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ConfigFile {
    #[serde(default)]
    profiles: Option<PathBuf>,
    #[serde(default)]
    workflows: Vec<Pair>,
    #[serde(default)]
    learn: bool,
    #[serde(default)]
    inventory_recount: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Pair {
    workflow: PathBuf,
    routine: PathBuf,
}

pub struct LiveConfig {
    profiles: RequestProfiles,
    workflows: Vec<(String, Workflow)>,
    templates: Vec<RoutineTemplate>,
    learn: bool,
    inventory_recount: bool,
}

fn invalid(message: String) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

impl LiveConfig {
    pub fn load(path: &Path) -> io::Result<Self> {
        let base = path.parent().unwrap_or(Path::new("."));
        let file: ConfigFile = serde_json::from_slice(&std::fs::read(path)?)
            .map_err(|error| invalid(format!("invalid live config {}: {error}", path.display())))?;
        let profiles = match &file.profiles {
            Some(profiles) => RequestProfiles::load(&base.join(profiles))?,
            None => RequestProfiles::default(),
        };
        if file.workflows.is_empty() && !file.learn && !file.inventory_recount {
            return Err(invalid(
                "a live config needs a workflow, learning, or inventory_recount".into(),
            ));
        }
        let mut workflows = Vec::new();
        let mut templates = Vec::new();
        for pair in &file.workflows {
            let json = std::fs::read_to_string(base.join(&pair.workflow))?;
            let workflow = Workflow::from_json(&json)?;
            let id = serde_json::from_str::<Value>(&json)
                .ok()
                .and_then(|value| value["workflow_id"].as_str().map(str::to_owned))
                .unwrap_or_default();
            let routine = base.join(&pair.routine);
            let template =
                RoutineTemplate::from_json(&std::fs::read(&routine)?).map_err(|error| {
                    invalid(format!(
                        "invalid routine template {}: {error}",
                        routine.display()
                    ))
                })?;
            if template.workflow_id != id {
                return Err(invalid(format!(
                    "{} starts routines for {}, not {id}",
                    routine.display(),
                    template.workflow_id
                )));
            }
            if id == INVENTORY_RECOUNT {
                return Err(invalid(format!(
                    "enable the bundled {id} with inventory_recount"
                )));
            }
            if workflows.iter().any(|(seen, _)| *seen == id) {
                return Err(invalid(format!("{id} is listed twice")));
            }
            workflows.push((id, workflow));
            templates.push(template);
        }
        Ok(Self {
            profiles,
            workflows,
            templates,
            learn: file.learn,
            inventory_recount: file.inventory_recount,
        })
    }

    pub fn learns(&self) -> bool {
        self.learn
    }

    pub fn workflow_ids(&self) -> Vec<&str> {
        self.workflows
            .iter()
            .map(|(id, _)| id.as_str())
            .chain(self.inventory_recount.then_some(INVENTORY_RECOUNT))
            .collect()
    }

    pub fn into_parts(self) -> (WatchConfig, Coordinator) {
        let config = self
            .workflows
            .into_iter()
            .fold(WatchConfig::new(self.profiles), |config, (_, workflow)| {
                config.with_workflow(workflow)
            });
        let config = if self.inventory_recount {
            config.with_workflow(inventory_recount())
        } else {
            config
        };
        let coordinator = Coordinator {
            inventory_recount: self.inventory_recount,
            ..Coordinator::new(self.templates)
        };
        (config, coordinator)
    }
}
