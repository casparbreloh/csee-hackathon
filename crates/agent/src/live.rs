use crate::{
    Change, Executed, Matcher, OfferExit, Prepared, Routine, RoutineOffer, Target, Trace,
    learn::{self, Landing, Learned, ObservedEdit},
    table::Sheet,
    text::Slot,
    text::same_label,
};
use carry_observation::{
    event_workflow::{SignalValue, Workflow},
    live_source::{Trigger, WatchConfig},
    request_profiles::RequestProfiles,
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
    fn fields(&mut self, app: &str) -> Result<Vec<Slot>, Self::Error>;
    fn folder(&mut self, app: &str, folder: &str) -> Result<Vec<String>, Self::Error>;
}

pub(crate) struct Snapshot {
    pub(crate) routine: Routine,
    pub(crate) revision: u64,
    pub(crate) grid: Option<Vec<Vec<String>>>,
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

    fn reads_focus(&self) -> bool {
        self.slots
            .iter()
            .any(|slot| matches!(slot, SlotTemplate::Text { .. }))
    }

    fn build<D: Desk>(&self, item: &str, session: &str, desk: &mut D) -> Option<Snapshot> {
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
        Some(Snapshot {
            routine: serde_json::from_value(routine).ok()?,
            revision: revision(row),
            grid: Some(grid),
        })
    }
}

#[derive(Clone)]
enum Source {
    Workflow(RoutineTemplate),
    Learned(Learned),
}

impl Source {
    fn anchor(&self) -> &str {
        match self {
            Self::Workflow(template) => template.anchor(),
            Self::Learned(learned) => learned.app(),
        }
    }

    fn reads_focus(&self) -> bool {
        match self {
            Self::Workflow(template) => template.reads_focus(),
            Self::Learned(learned) => learned.reads_focus(),
        }
    }

    fn model(&self) -> bool {
        match self {
            Self::Workflow(template) => template.model,
            Self::Learned(_) => false,
        }
    }

    fn build<D: Desk>(&self, item: &str, session: &str, desk: &mut D) -> Option<Snapshot> {
        match self {
            Self::Workflow(template) => template.build(item, session, desk),
            Self::Learned(learned) => learned.build(item, session, desk),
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

#[derive(PartialEq, Eq)]
struct Identity {
    item: String,
    session: String,
}

#[derive(Clone, Hash, PartialEq, Eq)]
struct Key {
    item: String,
    session: String,
    revision: u64,
}

struct Pending {
    source: Source,
    identity: Identity,
    evidence: Evidence,
    deadline_ms: u64,
    tried: bool,
}

struct Context {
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

enum Work {
    Build(Routine),
    Prepared(Box<(Prepared, Trace)>),
}

pub struct Ready {
    context: Arc<Context>,
    key: Key,
    work: Work,
}

pub struct Decided {
    context: Arc<Context>,
    key: Key,
    prepared: Option<Prepared>,
    trace: Option<Trace>,
}

struct Warm {
    context: Arc<Context>,
    key: Key,
    prepared: Prepared,
    trace: Trace,
}

pub struct Staged {
    key: Key,
    grid: Option<Vec<Vec<String>>>,
    offered: Offered,
}

impl Staged {
    pub fn changes(&self) -> &[Change] {
        self.offered.changes()
    }

    pub fn placement_grid(&self, sheet: &mut impl Sheet) -> Option<Vec<Vec<String>>> {
        let Target::Cells { table, .. } = &self.changes().first()?.target else {
            return None;
        };
        let grid = sheet.grid(table).ok()?;
        (self.grid.as_ref() == Some(&grid)).then_some(grid)
    }
}

pub struct Offered {
    context: Arc<Context>,
    offer: RoutineOffer,
    trace: Trace,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Declined {
    Changed,
    Unread,
}

impl Offered {
    pub fn changes(&self) -> &[Change] {
        self.offer.changes()
    }

    pub fn runs(&self) -> usize {
        self.offer.runs()
    }

    pub fn app(&self) -> &str {
        self.context.source.anchor()
    }

    pub fn trace_id(&self) -> &str {
        self.trace.id()
    }

    pub fn end(self, exit: OfferExit) -> Trace {
        self.offer.end(exit);
        self.trace
    }
}

#[derive(Default)]
pub struct Coordinator {
    templates: Vec<RoutineTemplate>,
    pending: Option<Pending>,
    warm: Option<Warm>,
    in_flight: Weak<Context>,
    generation: u64,
    decided: HashSet<Key>,
    order: VecDeque<Key>,
    links: VecDeque<(String, Evidence)>,
    history: learn::History,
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

impl Coordinator {
    pub fn new(templates: Vec<RoutineTemplate>) -> Self {
        Self {
            templates,
            ..Self::default()
        }
    }

    pub fn observe(&mut self, trigger: Trigger) -> bool {
        let Some(template) = self
            .templates
            .iter()
            .position(|t| t.workflow_id == trigger.candidate.workflow_id)
        else {
            return false;
        };
        if !names_item(&trigger) {
            return false;
        }
        let identity = Identity {
            item: trigger.candidate.request_id.clone(),
            session: trigger.session_id.clone(),
        };
        let matched_ms = trigger
            .facts
            .iter()
            .map(|fact| fact.observed_at_ms)
            .max()
            .unwrap_or_default();
        if self.keeps(&identity, matched_ms) {
            return true;
        }
        self.start(Pending {
            source: Source::Workflow(self.templates[template].clone()),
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

    pub fn record(&mut self, edit: ObservedEdit) -> bool {
        self.history.record(edit)
    }

    pub fn history(&self) -> &learn::History {
        &self.history
    }

    pub fn forget(&mut self) {
        self.history.clear();
    }

    pub fn land(&mut self, landing: Landing) -> bool {
        let Some(learned) = self.history.learned(&landing) else {
            return false;
        };
        let identity = Identity {
            item: landing.item.as_str().to_owned(),
            session: landing.session_id.clone(),
        };
        if self.keeps(&identity, landing.at_ms) {
            return true;
        }
        let evidence = Evidence {
            workflow_id: LEARNED.to_owned(),
            session_id: landing.session_id,
            cursor: landing.at_ms,
            evidence_event_ids: learned.evidence(),
        };
        self.start(Pending {
            source: Source::Learned(learned),
            identity,
            evidence,
            deadline_ms: landing.expires_at_ms,
            tried: false,
        });
        true
    }

    fn keeps(&self, identity: &Identity, at_ms: u64) -> bool {
        self.pending
            .as_ref()
            .is_some_and(|pending| pending.identity == *identity && pending.deadline_ms >= at_ms)
            || self.in_flight.upgrade().is_some_and(|context| {
                context.identity == *identity && context.valid(self.generation, at_ms)
            })
    }

    fn start(&mut self, pending: Pending) {
        self.generation += 1;
        self.warm = None;
        self.pending = Some(pending);
    }

    pub fn waiting(&self) -> Option<&str> {
        self.pending
            .as_ref()
            .map(|pending| pending.source.anchor())
            .or_else(|| self.warm.as_ref().map(|warm| warm.context.source.anchor()))
    }

    pub fn prepared(&self) -> bool {
        self.warm.is_some()
    }

    pub fn interrupt(&mut self) {
        self.pending = None;
        self.warm = None;
        self.generation += 1;
    }

    pub fn evidence(&self, trace_id: &str) -> Option<&Evidence> {
        self.links
            .iter()
            .find(|(id, _)| id == trace_id)
            .map(|(_, evidence)| evidence)
    }

    pub fn due<D: Desk>(&mut self, desk: &mut D, now_ms: u64) -> Option<Ready> {
        if let Some(warm) = &self.warm {
            if !warm.context.valid(self.generation, now_ms) {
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
        let pending = self.pending.as_mut()?;
        if now_ms > pending.deadline_ms {
            self.pending = None;
            return None;
        }
        let source = &pending.source;
        if !desk.frontmost(source.anchor()) {
            if pending.tried || source.reads_focus() {
                return None;
            }
            pending.tried = true;
        }
        let Identity { item, session, .. } = &pending.identity;
        let Snapshot {
            routine, revision, ..
        } = source.build(item, session, desk)?;
        let key = Key {
            item: item.clone(),
            session: session.clone(),
            revision,
        };
        let pending = self.pending.take()?;
        if self.decided.contains(&key) {
            return None;
        }
        let context = Arc::new(Context {
            generation: self.generation,
            source: pending.source,
            identity: pending.identity,
            evidence: pending.evidence,
            deadline_ms: pending.deadline_ms,
        });
        self.in_flight = Arc::downgrade(&context);
        Some(Ready {
            context,
            key,
            work: Work::Build(routine),
        })
    }

    pub async fn decide(ready: Ready, model: Option<Matcher<'_>>) -> Decided {
        let Ready { context, key, work } = ready;
        let (result, trace) = match work {
            Work::Prepared(warm) => {
                let (prepared, trace) = *warm;
                (Ok(Some(prepared)), trace)
            }
            Work::Build(routine) => {
                let fallback = model
                    .filter(|m| context.source.model() && matches!(m, Matcher::Description { .. }));
                Trace::prepare_with_fallback(Matcher::Identity, fallback, routine).await
            }
        };
        Decided {
            context,
            key,
            trace: result.is_ok().then_some(trace),
            prepared: result.ok().flatten(),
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
        } = decided;
        let now_ms = sync(self);
        let mut trace = trace?;
        let Some(prepared) = prepared else {
            if context.generation == self.generation {
                self.remember(key);
            }
            return None;
        };
        if !context.valid(self.generation, now_ms) {
            return None;
        }
        let anchor = context.source.anchor();
        if !desk.frontmost(anchor) {
            self.warm = Some(Warm {
                context,
                key,
                prepared,
                trace,
            });
            return None;
        }
        let Identity { item, session, .. } = &context.identity;
        let current = context.source.build(item, session, desk);
        let lost_focus = current.is_some() && !desk.frontmost(anchor);
        let now_ms = sync(self);
        if !context.valid(self.generation, now_ms) {
            return None;
        }
        if lost_focus {
            self.warm = Some(Warm {
                context,
                key,
                prepared,
                trace,
            });
            return None;
        }
        let (routine, grid) = current
            .map(|s| (Some(s.routine), s.grid))
            .unwrap_or_default();
        let offer = trace.confirm(prepared, routine)?;
        Some(Staged {
            key,
            grid,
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
    ) -> bool {
        let focused = desk.frontmost(context.source.anchor());
        let now_ms = sync(self);
        focused && context.valid(self.generation, now_ms)
    }

    pub fn present(
        &mut self,
        staged: Staged,
        desk: &mut impl Desk,
        sync: impl FnOnce(&mut Self) -> u64,
    ) -> Option<Offered> {
        let Staged { key, offered, .. } = staged;
        if !self.current(&offered.context, desk, sync) {
            return None;
        }
        self.remember(key);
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
        if !self.current(&context, desk, &mut sync) {
            offer.end(OfferExit::ContextChanged);
            return (Err(Declined::Changed), trace);
        }
        let Identity { item, session, .. } = &context.identity;
        let current = context.source.build(item, session, desk);
        if !self.current(&context, desk, &mut sync) {
            offer.end(OfferExit::ContextChanged);
            return (Err(Declined::Changed), trace);
        }
        let Some(Snapshot {
            routine: current, ..
        }) = current
        else {
            offer.end(OfferExit::RefreshError);
            return (Err(Declined::Unread), trace);
        };
        let result = offer
            .accept_if(&current, adapter, &mut || {
                self.current(&context, desk, &mut sync)
            })
            .ok_or(Declined::Changed);
        (result, trace)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ConfigFile {
    #[serde(default)]
    profiles: Option<PathBuf>,
    workflows: Vec<Pair>,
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
        if file.workflows.is_empty() {
            return Err(invalid("a live config needs at least one workflow".into()));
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
        })
    }

    pub fn workflow_ids(&self) -> Vec<&str> {
        self.workflows.iter().map(|(id, _)| id.as_str()).collect()
    }

    pub fn into_parts(self) -> (WatchConfig, Coordinator) {
        let config = self
            .workflows
            .into_iter()
            .fold(WatchConfig::new(self.profiles), |config, (_, workflow)| {
                config.with_workflow(workflow)
            });
        (config, Coordinator::new(self.templates))
    }
}
