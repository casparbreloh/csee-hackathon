mod progress;
mod recount;
mod signals;
mod source;

use std::{
    collections::{HashSet, VecDeque},
    io,
    sync::Arc,
};

use carry_trace::{Attempt, Cause, Emitter, Fact, Input, Producer, Reason, Source};
use serde::Serialize;

use crate::{
    capture::Observation,
    changes::ChangeConfig,
    event_workflow::{
        DecisionMode, NamedSignal, SignalFrame, Transition, TriggerCandidate, Workflow,
        WorkflowEngine, WorkflowLabels,
    },
    purchase_trigger::ReplayContext,
    request_profiles::RequestProfiles,
};

use self::signals::{Focus, ObservationSignals};

pub use progress::{ProgressState, ProgressStep, WorkflowProgress};
pub use recount::{
    INVENTORY_RECOUNT, RecountEvidence, RecountPermit, STOCK_TABLE, parse_recount_quantity,
};
pub use source::{Captured, LiveSource, SourceStatus};

pub fn inventory_recount() -> Workflow {
    Workflow::from_json(include_str!("../../workflows/inventory-recount.json"))
        .expect("bundled inventory recount workflow")
}

fn recount_capture() -> ChangeConfig {
    ChangeConfig::new()
        .for_numbers_table(STOCK_TABLE)
        .with_numbers_document_ids()
}

const DELIVERED_LIMIT: usize = 1024;

pub(crate) type Wake = Arc<dyn Fn() + Send + Sync>;
type ObservationInput = Box<dyn Fn(&Observation) + Send>;

pub struct WatchConfig {
    profiles: RequestProfiles,
    workflows: Vec<(Workflow, DecisionMode)>,
    wake: Option<Wake>,
    changes: Option<ChangeConfig>,
    trace: Option<Producer>,
    input: Option<ObservationInput>,
}

impl WatchConfig {
    pub fn new(profiles: RequestProfiles) -> Self {
        Self {
            profiles,
            workflows: Vec::new(),
            wake: None,
            changes: None,
            trace: None,
            input: None,
        }
    }

    pub fn on_observation(mut self, capture: impl Fn(&Observation) + Send + 'static) -> Self {
        self.input = Some(Box::new(capture));
        self
    }

    pub fn with_trace(mut self, trace: Producer) -> Self {
        self.trace = Some(trace);
        self
    }

    pub fn on_trigger(mut self, wake: impl Fn() + Send + Sync + 'static) -> Self {
        self.wake = Some(Arc::new(wake));
        self
    }

    pub fn with_changes(mut self, changes: ChangeConfig) -> Self {
        self.changes = Some(changes);
        self
    }

    pub fn with_workflow(self, workflow: Workflow) -> Self {
        self.with_decisions(workflow, DecisionMode::Disabled)
    }

    pub fn with_decisions(mut self, workflow: Workflow, decisions: DecisionMode) -> Self {
        self.workflows.push((workflow, decisions));
        self
    }

    fn watches_recount(&self) -> bool {
        self.uses(recount::START) || self.uses(recount::COMMIT)
    }

    pub(crate) fn capture_changes(&self) -> Option<ChangeConfig> {
        if self.watches_recount() {
            Some(
                self.changes
                    .clone()
                    .map_or_else(recount_capture, ChangeConfig::with_numbers_document_ids),
            )
        } else {
            self.changes.clone()
        }
    }

    pub(crate) fn check_capturable(&self) -> io::Result<()> {
        if self.workflows.is_empty() && self.changes.is_none() {
            return Err(invalid_input(
                "live capture needs at least one workflow or change capture",
            ));
        }
        for (workflow, decisions) in &self.workflows {
            if matches!(decisions, DecisionMode::Live(_)) {
                return Err(invalid_input(format!(
                    "workflow {} cannot send live capture to a model",
                    workflow.id
                )));
            }
            if let Some(signal) = workflow.wait_signals().find(|signal| {
                !ObservationSignals::captures(signal)
                    && ![recount::START, recount::COMMIT].contains(signal)
            }) {
                return Err(invalid_input(format!(
                    "workflow {} waits for {signal}, which live capture does not produce",
                    workflow.id
                )));
            }
        }
        Ok(())
    }

    pub(crate) fn uses(&self, signal: &str) -> bool {
        self.workflows
            .iter()
            .any(|(workflow, _)| workflow.wait_signals().any(|name| name == signal))
    }

    pub(crate) fn profiles(&self) -> &RequestProfiles {
        &self.profiles
    }

    pub(crate) fn take_wake(&mut self) -> Option<Wake> {
        self.wake.take()
    }

    pub(crate) fn changes(&self) -> Option<&ChangeConfig> {
        self.changes.as_ref()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Trigger {
    pub candidate: TriggerCandidate,
    pub session_id: String,
    pub cursor: u64,
    pub facts: Vec<NamedSignal>,
    #[serde(skip)]
    observation_id: String,
    #[serde(skip)]
    attempt: Option<Attempt>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recount: Option<RecountEvidence>,
    #[serde(skip)]
    recount_permit: Option<RecountPermit>,
}

impl Trigger {
    pub fn attempt(&self) -> Option<&Attempt> {
        self.attempt.as_ref()
    }

    pub fn recount_permit(&self) -> Option<&RecountPermit> {
        self.recount_permit.as_ref()
    }

    fn matched(&mut self, trace: &Producer) {
        let attempt = trace.attempt(Cause {
            session_id: self.session_id.clone(),
            cursor: self.cursor,
            observation_id: self.observation_id.clone(),
            evidence_event_ids: self.candidate.evidence_event_ids.clone(),
        });
        attempt.emit(
            Emitter::Observation,
            Fact::Matched {
                workflow: self.candidate.workflow_id.clone(),
            },
            None,
        );
        let inputs = if let Some(recount) = &self.recount {
            [
                (
                    "Initial count committed",
                    &self.candidate.evidence_event_ids[0],
                ),
                ("Independent recount committed", &recount.commit_events[0]),
                (
                    "Reason committed for the same document and bin",
                    &recount.commit_events[1],
                ),
            ]
            .into_iter()
            .map(|(title, id)| Input {
                title: title.into(),
                observation_id: Some(id.clone()),
                seen: true,
            })
            .collect()
        } else {
            self.facts
                .iter()
                .map(|signal| input(&signal.name, Some(signal)))
                .collect()
        };
        attempt.emit(
            Emitter::Observation,
            Fact::Inputs {
                key: workflow_key(&self.candidate.workflow_id, self.candidate.workflow_version),
                inputs,
            },
            None,
        );
        self.attempt = Some(attempt);
    }

    fn dropped(&self, reason: Reason) {
        if let Some(attempt) = &self.attempt {
            attempt.emit(Emitter::Observation, Fact::Dropped { reason }, None);
        }
    }

    pub fn is_stale_at(&self, now_ms: u64) -> bool {
        self.candidate.is_stale_at(now_ms)
    }
}

struct Slot {
    engine: WorkflowEngine,
    labels: WorkflowLabels,
    progress: WorkflowProgress,
    waits: Vec<String>,
    facts: Vec<NamedSignal>,
    resume_on_app_switch: bool,
    published: Option<carry_trace::Watch>,
}

fn workflow_key(id: &str, version: u32) -> String {
    format!("workflow:{id}:{version}")
}

fn input(name: &str, observed: Option<&NamedSignal>) -> Input {
    Input {
        title: name.to_owned(),
        observation_id: observed.map(|signal| signal.observation_id.clone()),
        seen: observed.is_some(),
    }
}

enum Mark {
    Clear,
    Bind(NamedSignal),
    Take(String),
}

impl Mark {
    fn of(transition: &Transition<'_>, waits: &[String]) -> Option<Self> {
        match transition {
            Transition::Reset | Transition::Expired(_) | Transition::Held { .. } => {
                Some(Mark::Clear)
            }
            Transition::Selected {
                continues: false, ..
            } => Some(Mark::Clear),
            Transition::Bound { .. } => Some(Mark::Take(waits[0].clone())),
            Transition::Selected { signal, .. } => Some(Mark::Take((*signal).into())),
            Transition::Waiting { signal, .. } => waits
                .iter()
                .position(|name| name == signal)
                .and_then(|next| next.checked_sub(1))
                .map(|taken| Mark::Take(waits[taken].clone())),
            Transition::Candidate { .. } => waits.last().cloned().map(Mark::Take),
            Transition::Checking { .. } | Transition::Mismatch { .. } => None,
        }
    }
}

impl Slot {
    fn clear_watch(&mut self, trace: Option<&Producer>) {
        if let (Some(trace), Some(previous)) = (trace, self.published.take()) {
            trace.clear_watch(Emitter::Observation, previous.key);
        }
    }

    fn publish(&mut self, trace: Option<&Producer>) {
        let Some(trace) = trace else { return };
        let Some(next) = self.engine.awaiting() else {
            self.clear_watch(Some(trace));
            return;
        };
        let watch = carry_trace::Watch {
            key: workflow_key(&self.progress.rule, self.progress.workflow_version),
            title: self.progress.title.clone(),
            source: Source::Workflow,
            status: "pending".into(),
            inputs: self
                .waits
                .iter()
                .map(|name| input(name, self.facts.iter().find(|signal| signal.name == *name)))
                .collect(),
            next: self
                .labels
                .waiting
                .get(next)
                .map_or(next, String::as_str)
                .to_owned(),
        };
        if self.published.as_ref() != Some(&watch) {
            trace.watch(Emitter::Observation, watch.clone());
            self.published = Some(watch);
        }
    }

    fn record(&mut self, marks: Vec<(Mark, bool)>, frame: &SignalFrame) {
        for (mark, bound) in marks {
            if bound {
                self.facts.clear();
            }
            match mark {
                Mark::Clear => self.facts.clear(),
                Mark::Bind(fact) => self.facts = vec![fact],
                Mark::Take(name) => {
                    if let Some(signal) = frame.signals.iter().find(|signal| signal.name == name)
                        && !self.facts.contains(signal)
                    {
                        self.facts.push(signal.clone());
                    }
                }
            }
        }
    }
}

pub struct Watch {
    slots: Vec<Slot>,
    trace: Option<Producer>,
    signals: ObservationSignals,
    recount: Option<recount::RecountSignals>,
    delivered: HashSet<(String, u32, [String; 2])>,
    order: VecDeque<(String, u32, [String; 2])>,
}

impl Watch {
    pub fn new(config: WatchConfig) -> Self {
        let recount = config.watches_recount().then(recount::RecountSignals::new);
        let slots = config
            .workflows
            .into_iter()
            .map(|(mut workflow, decisions)| {
                let labels = std::mem::take(&mut workflow.labels);
                let waits = workflow.wait_signals().map(str::to_owned).collect();
                let progress = WorkflowProgress::watching(
                    labels.title.clone().unwrap_or_else(|| workflow.id.clone()),
                    workflow.id.clone(),
                    workflow.version,
                );
                Slot {
                    resume_on_app_switch: workflow.resume_on_app_switch,
                    engine: WorkflowEngine::new(workflow).with_decisions(decisions),
                    labels,
                    progress,
                    waits,
                    facts: Vec::new(),
                    published: None,
                }
            })
            .collect();
        Self {
            slots,
            trace: config.trace,
            signals: ObservationSignals::new(config.profiles),
            recount,
            delivered: HashSet::new(),
            order: VecDeque::new(),
        }
    }

    pub fn progress(&self) -> Vec<WorkflowProgress> {
        self.slots
            .iter()
            .map(|slot| slot.progress.clone())
            .collect()
    }

    pub async fn observe(&mut self, event: &Observation) -> io::Result<Vec<Trigger>> {
        self.observe_with_progress(event, |_| {}).await
    }

    pub async fn observe_with_progress(
        &mut self,
        event: &Observation,
        mut on_progress: impl FnMut(&WorkflowProgress),
    ) -> io::Result<Vec<Trigger>> {
        let mut extracted = self.signals.extract(event);
        let recount = self.recount.as_mut().and_then(|recount| {
            if extracted.discontinuity {
                recount.interrupt();
            } else if matches!(extracted.focus, Focus::Lost) || !extracted.accepted {
                recount.invalidate();
            } else if matches!(extracted.focus, Focus::Activated(_)) {
                recount.retire_offer();
            }
            extracted
                .accepted
                .then(|| recount.extract(event, &mut extracted.frame))
                .flatten()
        });
        for slot in &mut self.slots {
            let keep = match &extracted.focus {
                Focus::Kept => true,
                Focus::Lost => false,
                Focus::Activated(app) => {
                    slot.resume_on_app_switch
                        || slot
                            .engine
                            .awaiting()
                            .is_none_or(|signal| self.signals.produces(app, signal))
                }
            };
            if !keep && slot.engine.awaiting().is_some() {
                slot.engine.clear_binding();
                slot.facts.clear();
                slot.clear_watch(self.trace.as_ref());
                if slot.progress.reset() {
                    on_progress(&slot.progress);
                }
            }
        }
        self.ingest_frame(&extracted.frame, recount.as_ref(), on_progress)
            .await
    }

    pub async fn ingest(&mut self, frame: &SignalFrame) -> io::Result<Vec<Trigger>> {
        self.ingest_with_progress(frame, |_| {}).await
    }

    pub async fn ingest_with_progress(
        &mut self,
        frame: &SignalFrame,
        on_progress: impl FnMut(&WorkflowProgress),
    ) -> io::Result<Vec<Trigger>> {
        self.ingest_frame(frame, None, on_progress).await
    }

    async fn ingest_frame(
        &mut self,
        frame: &SignalFrame,
        recount: Option<&RecountEvidence>,
        mut on_progress: impl FnMut(&WorkflowProgress),
    ) -> io::Result<Vec<Trigger>> {
        let mut candidates = Vec::new();
        let mut failure = None;
        for slot in &mut self.slots {
            let Slot {
                engine,
                labels,
                progress,
                waits,
                ..
            } = slot;
            let mut marks = Vec::new();
            let mut reset = false;
            let result = engine
                .ingest_with_progress(frame, |transition| {
                    let bound = matches!(transition, Transition::Bound { .. });
                    reset |= matches!(transition, Transition::Reset | Transition::Expired(_));
                    if let Transition::Candidate {
                        bind_fact: Some(fact),
                        ..
                    } = &transition
                    {
                        marks.push((Mark::Bind((*fact).clone()), false));
                    }
                    marks.extend(Mark::of(&transition, waits).map(|mark| (mark, bound)));
                    if progress.apply(labels, transition) {
                        if progress.rule == INVENTORY_RECOUNT && progress.state == ProgressState::Candidate
                            && let Some(evidence) = recount
                            && let Some(step) = progress.steps.last_mut()
                        {
                            step.evidence.insert(1, evidence.commit_events[0].clone());
                            step.label = "Same-bin recount and reason committed".into();
                            step.note = Some(format!("{}: recount {}, expected {}, reason {}. Agent checks whether to offer.", evidence.row_key, evidence.recount, evidence.expected, evidence.reason));
                        }
                        on_progress(progress);
                    }
                })
                .await;
            if reset {
                if slot.progress.rule == INVENTORY_RECOUNT
                    && let Some(recount) = &mut self.recount
                {
                    recount.invalidate();
                }
                slot.clear_watch(self.trace.as_ref());
            }
            if !marks.is_empty() {
                slot.record(marks, frame);
                slot.publish(self.trace.as_ref());
            }
            match result {
                Ok(Some(candidate)) => candidates.push(Trigger {
                    recount: (candidate.workflow_id == INVENTORY_RECOUNT)
                        .then_some(recount)
                        .flatten()
                        .cloned(),
                    candidate,
                    session_id: frame.event.session_id.clone(),
                    cursor: frame.event.sequence,
                    facts: std::mem::take(&mut slot.facts),
                    observation_id: frame.event.event_id.clone(),
                    attempt: None,
                    recount_permit: None,
                }),
                Ok(None) => {}
                Err(error) => {
                    failure = Some(error);
                    break;
                }
            }
        }
        if let Some(error) = failure {
            for slot in &mut self.slots {
                slot.engine.clear_binding();
                slot.facts.clear();
                slot.clear_watch(self.trace.as_ref());
                slot.progress.step(
                    ProgressState::Held,
                    "Input could not be processed",
                    "input",
                    &[],
                );
                on_progress(&slot.progress);
            }
            return Err(error);
        }
        candidates.retain(|trigger| self.first_delivery(&trigger.candidate));
        for trigger in &mut candidates {
            if trigger.recount.is_some() {
                trigger.recount_permit = self.recount.as_ref().map(recount::RecountSignals::permit);
            }
        }
        Ok(candidates)
    }

    pub fn finish(&mut self, mut on_progress: impl FnMut(&WorkflowProgress)) {
        for slot in &mut self.slots {
            if slot.progress.state == ProgressState::Pending {
                slot.progress.step(
                    ProgressState::Held,
                    "Replay ended before a match",
                    "end",
                    &[],
                );
                on_progress(&slot.progress);
            }
        }
    }

    pub(crate) fn restore(&mut self, context: ReplayContext, profiles: RequestProfiles) -> bool {
        let Some(recorded) = context.recorded_capture() else {
            return false;
        };
        self.signals = ObservationSignals::new(profiles);
        self.signals.restore(recorded);
        true
    }

    pub fn interrupt(&mut self, mut on_progress: impl FnMut(&WorkflowProgress)) {
        if let Some(recount) = &mut self.recount {
            recount.interrupt();
        }
        for slot in &mut self.slots {
            slot.engine.clear_binding();
            slot.facts.clear();
            slot.clear_watch(self.trace.as_ref());
            if slot.progress.reset() {
                on_progress(&slot.progress);
            }
        }
    }

    fn first_delivery(&mut self, candidate: &TriggerCandidate) -> bool {
        let key = (
            candidate.workflow_id.clone(),
            candidate.workflow_version,
            candidate.evidence_event_ids.clone(),
        );
        if !self.delivered.insert(key.clone()) {
            return false;
        }
        self.order.push_back(key);
        if self.order.len() > DELIVERED_LIMIT
            && let Some(oldest) = self.order.pop_front()
        {
            self.delivered.remove(&oldest);
        }
        true
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        for slot in &mut self.slots {
            slot.clear_watch(self.trace.as_ref());
        }
    }
}

fn invalid_input(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message.into())
}
