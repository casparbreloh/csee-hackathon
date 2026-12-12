use crate::{
    Change, Executed, Matcher, OfferExit, Prepared, Routine, RoutineOffer, Trace,
    learn::{self, Landing, Learned, ObservedEdit},
    text::Slot,
    text::same_label,
};
use carry_observation::{
    event_workflow::{SignalValue, Workflow},
    live_source::{Trigger, WatchConfig},
    request_profiles::RequestProfiles,
};
use carry_trace::{Attempt, Emitter, Fact, Reason, ResultKind, Source as CandidateSource};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{HashSet, VecDeque, hash_map::DefaultHasher},
    hash::{Hash, Hasher},
    io,
    path::{Path, PathBuf},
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

    fn build<D: Desk>(&self, item: &str, session: &str, desk: &mut D) -> Option<(Vec<u8>, u64)> {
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
        let lookup = |row: &[String]| {
            let header = header.to_vec();
            let row = row.to_vec();
            move |name: &str| position(&header, name).map_or_else(String::new, |at| text(&row, at))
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
                    "changes": self.slots.iter().map(|slot| slot.example(table, &key, lookup(other))).collect::<Vec<_>>(),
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
                    "target": slot.current(table, item, lookup(row), desk)?,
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
        let bytes = serde_json::to_vec(&routine).ok()?;
        Routine::from_json(&bytes).ok()?;
        Some((bytes, revision(row)))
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

    fn build<D: Desk>(&self, item: &str, session: &str, desk: &mut D) -> Option<(Vec<u8>, u64)> {
        match self {
            Self::Workflow(template) => template.build(item, session, desk),
            Self::Learned(learned) => learned.build(item, session, desk),
        }
    }

    fn fresh<D: Desk>(&self, item: &str, session: &str, desk: &mut D) -> Option<Routine> {
        Routine::from_json(&self.build(item, session, desk)?.0).ok()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Evidence {
    pub workflow_id: String,
    pub session_id: String,
    pub cursor: u64,
    pub evidence_event_ids: [String; 2],
}

#[derive(Clone, PartialEq, Eq)]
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

enum Work {
    Build(Vec<u8>),
    Prepared(Box<(Prepared, Trace)>),
}

pub struct Ready {
    context: Context,
    key: Key,
    work: Work,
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
    context: Context,
    key: Key,
    prepared: Option<Prepared>,
    trace: Option<Trace>,
}

struct Warm {
    context: Context,
    key: Key,
    prepared: Prepared,
    trace: Trace,
}

pub struct Offered {
    context: Context,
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

#[derive(Default)]
pub struct Coordinator {
    templates: Vec<RoutineTemplate>,
    pending: Option<Pending>,
    warm: Option<Warm>,
    in_flight: Option<Identity>,
    showing: Option<Identity>,
    generation: u64,
    decided: HashSet<Key>,
    order: VecDeque<Key>,
    links: VecDeque<(String, Evidence)>,
    history: learn::History,
}

fn revision(row: &[String]) -> u64 {
    let mut hasher = DefaultHasher::new();
    row.hash(&mut hasher);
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

    pub fn observe(&mut self, trigger: Trigger) -> bool {
        let attempt = trigger.attempt().cloned();
        emit(
            attempt.as_ref(),
            Fact::Proposed {
                source: CandidateSource::Workflow,
            },
            None,
        );
        let Some(template) = self
            .templates
            .iter()
            .position(|t| t.workflow_id == trigger.candidate.workflow_id)
        else {
            emit(
                attempt.as_ref(),
                Fact::Dropped {
                    reason: Reason::NoTemplate,
                },
                None,
            );
            return false;
        };
        if !names_item(&trigger) {
            emit(
                attempt.as_ref(),
                Fact::Dropped {
                    reason: Reason::InvalidEvidence,
                },
                None,
            );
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
            attempt: None,
            held: None,
            source: Source::Learned(learned),
            identity,
            evidence,
            deadline_ms: landing.expires_at_ms,
            tried: false,
        });
        true
    }

    fn keeps(&self, identity: &Identity, at_ms: u64) -> bool {
        self.in_flight.as_ref() == Some(identity)
            || self.showing.as_ref() == Some(identity)
            || self.pending.as_ref().is_some_and(|pending| {
                pending.identity == *identity && pending.deadline_ms >= at_ms
            })
            || self.warm.as_ref().is_some_and(|warm| {
                warm.context.identity == *identity && warm.context.deadline_ms >= at_ms
            })
    }

    fn start(&mut self, pending: Pending) {
        self.generation += 1;
        self.clear_waiting(Reason::Superseded);
        self.showing = None;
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
        self.in_flight = None;
        self.showing = None;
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
                self.in_flight = Some(context.identity.clone());
                return Some(Ready {
                    context,
                    key,
                    work: Work::Prepared(Box::new((prepared, trace))),
                });
            }
        }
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
        if !desk.frontmost(source.anchor()) {
            if pending.tried || source.reads_focus() {
                pending.hold(Reason::AwaitingFocus);
                return None;
            }
            pending.tried = true;
        }
        let Identity { item, session, .. } = &pending.identity;
        let Some((routine, revision)) = pending.source.build(item, session, desk) else {
            pending.hold(Reason::ContextUnavailable);
            return None;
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
        self.in_flight = Some(pending.identity.clone());
        Some(Ready {
            context: Context {
                attempt: pending.attempt,
                generation: self.generation,
                source: pending.source,
                identity: pending.identity,
                evidence: pending.evidence,
                deadline_ms: pending.deadline_ms,
            },
            key,
            work: Work::Build(routine),
        })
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
        let routine = match work {
            Work::Prepared(warm) => {
                let (prepared, trace) = *warm;
                return Decided {
                    context,
                    key,
                    prepared: Some(prepared),
                    trace: Some(trace),
                };
            }
            Work::Build(routine) => routine,
        };
        emit(context.attempt.as_ref(), Fact::Preparing, None);
        let attempts = [
            Some(Matcher::Identity),
            model.filter(|_| context.source.model()),
        ];
        let mut outcome = (None, None);
        for matcher in attempts.into_iter().flatten() {
            let Ok(parsed) = Routine::from_json(&routine) else {
                emit(
                    context.attempt.as_ref(),
                    Fact::Dropped {
                        reason: Reason::DecisionFailed,
                    },
                    None,
                );
                break;
            };
            let (result, trace) = Trace::prepare_routine(matcher, parsed).await;
            if let Some(record) = &mut record
                && let Ok(input) = serde_json::from_slice(&routine)
            {
                let (model, identity) = match matcher {
                    Matcher::Identity => ("identity", &[][..]),
                    Matcher::Description {
                        model, identity, ..
                    } => (model, identity),
                };
                record(DecisionCheckpoint {
                    attempt_id: context.attempt.as_ref().map(Attempt::id),
                    agent_trace_id: trace.id().into(),
                    matcher: model.into(),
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
            match result {
                Ok(Some(prepared)) => {
                    emit(context.attempt.as_ref(), Fact::Prepared, Some(&trace));
                    outcome = (Some(prepared), Some(trace));
                    break;
                }
                Ok(None) => outcome = (None, Some(trace)),
                Err(_) => {
                    emit(
                        context.attempt.as_ref(),
                        Fact::Dropped {
                            reason: Reason::DecisionFailed,
                        },
                        Some(&trace),
                    );
                    outcome = (None, None);
                    break;
                }
            }
        }
        Decided {
            context,
            key,
            prepared: outcome.0,
            trace: outcome.1,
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
        now_ms: u64,
    ) -> Option<Offered> {
        let Decided {
            context,
            key,
            prepared,
            trace,
        } = decided;
        if self.in_flight.as_ref() == Some(&context.identity) {
            self.in_flight = None;
        }
        let mut trace = trace?;
        let Some(prepared) = prepared else {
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
        let Some(current) = context.source.fresh(item, session, desk) else {
            emit(
                context.attempt.as_ref(),
                Fact::Dropped {
                    reason: Reason::ContextUnavailable,
                },
                Some(&trace),
            );
            self.remember(key);
            return None;
        };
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
        let Some(offer) = trace.confirm(prepared, current) else {
            emit(
                context.attempt.as_ref(),
                Fact::Dropped {
                    reason: Reason::ContextChanged,
                },
                Some(&trace),
            );
            self.remember(key);
            return None;
        };
        self.remember(key);
        self.showing = Some(context.identity.clone());
        self.links
            .push_back((trace.id().to_owned(), context.evidence.clone()));
        if self.links.len() > REMEMBERED {
            self.links.pop_front();
        }
        emit(
            context.attempt.as_ref(),
            Fact::Ready {
                app: anchor.to_owned(),
                effects: offer.changes().len(),
            },
            Some(&trace),
        );
        Some(Offered {
            context,
            offer,
            trace,
        })
    }

    pub fn end(&mut self, offered: Offered, exit: OfferExit) -> Trace {
        self.close(&offered);
        offered.end(exit)
    }

    fn close(&mut self, offered: &Offered) {
        if self.showing.as_ref() == Some(&offered.context.identity) {
            self.showing = None;
        }
    }

    pub fn accept<'s, D: Desk, E: 's>(
        &mut self,
        offered: Offered,
        desk: &mut D,
        adapter: impl FnMut(&Change) -> Result<Box<dyn crate::Adapter<Error = E> + 's>, E>,
    ) -> (Result<Executed<E>, Declined>, Trace) {
        self.close(&offered);
        let Offered {
            context,
            offer,
            trace,
        } = offered;
        if context.generation != self.generation {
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
        let Identity { item, session, .. } = &context.identity;
        let Some(current) = context.source.fresh(item, session, desk) else {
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
            .accept_traced(
                &current,
                adapter,
                context
                    .attempt
                    .as_ref()
                    .map(|attempt| (attempt, trace.id())),
            )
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
