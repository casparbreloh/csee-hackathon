use crate::{
    capture::{AppIdentity, Change, Observation, Selection},
    event_workflow::{Check, Checkpoint, EventStamp, SignalValue, Workflow, WorkflowEngine},
    request_profiles::{RequestApp, RequestProfiles},
};

pub mod replay;

pub use crate::event_workflow::TriggerCandidate;

const NUMBERS_REQUEST: &str = "numbers.request_id";
const FINDER_REQUEST: &str = "finder.request_id";

#[derive(Debug, PartialEq, Eq, serde::Serialize)]
pub struct PurchaseDecision {
    pub request_id: String,
    pub filename: String,
    pub evidence_event_ids: [String; 2],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PurchaseHoldReason {
    UnknownSelection,
    AlreadySelectedMatchingFile,
    IdMismatch,
    ExpiredRequest,
    StreamGap,
}

#[derive(Debug, PartialEq, Eq, serde::Serialize)]
pub struct PurchaseHold {
    pub reason: PurchaseHoldReason,
    pub observation_event_id: String,
    pub evidence_event_ids: Vec<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum PurchaseOutcome {
    Ignored,
    Triggered(PurchaseDecision),
    Held(PurchaseHold),
}

struct MatchedPurchase {
    candidate: TriggerCandidate,
    filename: String,
}

impl MatchedPurchase {
    fn into_decision(self) -> PurchaseDecision {
        PurchaseDecision {
            request_id: self.candidate.request_id,
            filename: self.filename,
            evidence_event_ids: self.candidate.evidence_event_ids,
        }
    }
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct FinderSelection {
    selection: Selection,
    event_id: String,
}

pub struct PurchaseTrigger {
    profiles: RequestProfiles,
    engine: WorkflowEngine,
    granted: bool,
    app: Option<AppIdentity>,
    finder_baseline: Option<FinderSelection>,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct TriggerState {
    #[serde(flatten)]
    checkpoint: Checkpoint,
    granted: bool,
    app: Option<AppIdentity>,
    finder_baseline: Option<FinderSelection>,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum ReplayContext {
    PurchaseReplayContext {
        schema_version: u32,
        #[serde(flatten)]
        state: TriggerState,
    },
}

pub(crate) struct RecordedCapture {
    pub session_id: String,
    pub sequence: u64,
    pub granted: bool,
    pub foreground: Option<AppIdentity>,
    pub finder_baseline: Option<Selection>,
}

impl ReplayContext {
    pub(crate) fn recorded_capture(self) -> Option<RecordedCapture> {
        let ReplayContext::PurchaseReplayContext {
            schema_version: 1,
            state,
        } = self
        else {
            return None;
        };
        let (session_id, sequence) = state.checkpoint.position();
        Some(RecordedCapture {
            session_id: session_id.into(),
            sequence,
            granted: state.granted,
            foreground: state.app,
            finder_baseline: state.finder_baseline.map(|baseline| baseline.selection),
        })
    }
}

impl Default for PurchaseTrigger {
    fn default() -> Self {
        Self::with_profiles(RequestProfiles::default())
    }
}

impl PurchaseTrigger {
    pub(crate) fn pending_request(&self) -> Option<(&str, &str)> {
        self.engine
            .binding()
            .map(|item| (item.id.as_str(), item.event_id.as_str()))
    }

    pub(crate) fn replay_context(&self) -> ReplayContext {
        ReplayContext::PurchaseReplayContext {
            schema_version: 1,
            state: TriggerState {
                checkpoint: self.engine.checkpoint(),
                granted: self.granted,
                app: self.app.clone(),
                finder_baseline: self.finder_baseline.clone(),
            },
        }
    }

    pub(crate) fn replay_profiles(&self) -> serde_json::Value {
        self.profiles.replay_snapshot()
    }

    fn restore(&mut self, state: TriggerState, profiles: RequestProfiles) {
        self.engine.restore(state.checkpoint);
        self.granted = state.granted;
        self.app = state.app;
        self.finder_baseline = state.finder_baseline;
        self.profiles = profiles;
    }

    pub fn with_profiles(profiles: RequestProfiles) -> Self {
        let workflow = Workflow::from_json(include_str!("../workflows/numbers-finder.json"))
            .expect("built-in Numbers to Finder workflow");
        Self::with_workflow(profiles, workflow).expect("built-in Numbers to Finder signals")
    }

    fn with_workflow(profiles: RequestProfiles, workflow: Workflow) -> std::io::Result<Self> {
        workflow.require_signals(NUMBERS_REQUEST, FINDER_REQUEST)?;
        Ok(Self {
            profiles,
            engine: WorkflowEngine::new(workflow),
            granted: false,
            app: None,
            finder_baseline: None,
        })
    }

    pub fn ingest(&mut self, event: &Observation) -> Option<PurchaseDecision> {
        self.observe(event, |_, _| {})
            .map(MatchedPurchase::into_decision)
    }

    pub fn ingest_for_handoff(
        &mut self,
        event: &Observation,
        deliver: impl FnOnce(TriggerCandidate),
    ) {
        if let Some(matched) = self.observe(event, |_, _| {}) {
            deliver(matched.candidate);
        }
    }

    pub fn ingest_with_diagnostics(&mut self, event: &Observation) -> PurchaseOutcome {
        let mut outcome = PurchaseOutcome::Ignored;
        let decision = self.observe(event, |reason, evidence| {
            outcome = PurchaseOutcome::Held(PurchaseHold {
                reason,
                observation_event_id: event.event_id.clone(),
                evidence_event_ids: evidence.iter().map(|&id| id.to_owned()).collect(),
            });
        });
        decision.map_or(outcome, |matched| {
            PurchaseOutcome::Triggered(matched.into_decision())
        })
    }

    fn observe(
        &mut self,
        event: &Observation,
        mut hold: impl FnMut(PurchaseHoldReason, &[&str]),
    ) -> Option<MatchedPurchase> {
        use PurchaseHoldReason::*;

        let stamp = EventStamp::from(event);
        let advance = self.engine.advance(&stamp);
        if advance.reset {
            self.granted = false;
            self.app = None;
            self.finder_baseline = None;
        }
        match advance.gap {
            Some(Some(previous)) => hold(StreamGap, &[&previous]),
            Some(None) => hold(StreamGap, &[]),
            None => {}
        }
        if !advance.accept {
            return None;
        }

        match &event.change {
            Change::AccessibilityPermission { granted } => {
                self.granted = *granted;
                self.engine.clear_binding();
                self.finder_baseline = None;
            }
            Change::AppActivated { app } => {
                if self.app.as_ref().and_then(|app| self.profiles.app(app))
                    != Some(RequestApp::Numbers)
                    || self.profiles.app(app) != Some(RequestApp::Finder)
                {
                    self.engine.clear_binding();
                }
                self.finder_baseline = None;
                self.app = Some(app.clone());
            }
            Change::AccessibilityUnavailable { app, .. } if self.app.as_ref() == Some(app) => {
                self.engine.clear_binding();
                self.finder_baseline = None;
            }
            Change::SelectionChanged {
                app,
                window_title,
                selection,
            } if self.granted && self.app.as_ref() == Some(app) => match self.profiles.app(app) {
                Some(RequestApp::Numbers) => {
                    self.engine.clear_binding();
                    let title = window_title.as_deref()?;
                    if !self.profiles.numbers_window(title) {
                        return None;
                    }
                    if *selection == Selection::Unknown {
                        hold(UnknownSelection, &[]);
                    }
                    if let Some(id) = self.profiles.numbers_id(selection) {
                        self.engine.push(
                            &stamp,
                            NUMBERS_REQUEST,
                            Some(&SignalValue::Text(id.into())),
                        );
                    }
                }
                Some(RequestApp::Finder) => {
                    if !window_title
                        .as_deref()
                        .is_some_and(|title| self.profiles.finder_window(title))
                    {
                        if self.finder_baseline.take().is_some() {
                            self.engine.clear_binding();
                        }
                        return None;
                    }
                    if let Some(request) = self.engine.expire_at(stamp.observed_at_ms) {
                        hold(ExpiredRequest, &[&request.event_id]);
                        return None;
                    }
                    let request = self.engine.binding()?;
                    if *selection == Selection::Unknown {
                        hold(UnknownSelection, &[&request.event_id]);
                        self.finder_baseline = None;
                        return None;
                    }
                    let previous = self.finder_baseline.replace(FinderSelection {
                        selection: selection.clone(),
                        event_id: event.event_id.clone(),
                    });
                    let Selection::Selected(filename) = selection else {
                        return None;
                    };
                    let finder_id = self.profiles.finder_id(filename);
                    let matches_request = finder_id == Some(request.id.as_str());
                    let Some(previous) = previous else {
                        if matches_request {
                            hold(AlreadySelectedMatchingFile, &[&request.event_id]);
                        }
                        return None;
                    };
                    let evidence = [request.event_id.as_str(), previous.event_id.as_str()];
                    if &previous.selection == selection {
                        if matches_request {
                            hold(AlreadySelectedMatchingFile, &evidence);
                        }
                        return None;
                    }
                    let value = finder_id.map(|id| SignalValue::Text(id.into()));
                    match self.engine.push(&stamp, FINDER_REQUEST, value.as_ref()) {
                        Check::Triggered(candidate) => {
                            return Some(MatchedPurchase {
                                candidate,
                                filename: filename.clone(),
                            });
                        }
                        Check::Mismatch => {
                            let request = self.engine.binding()?;
                            hold(IdMismatch, &[&request.event_id, &previous.event_id]);
                        }
                        Check::Ignored | Check::Progressed => {}
                    }
                }
                Some(RequestApp::Mail) | None => {}
            },
            _ => {}
        }
        None
    }
}
