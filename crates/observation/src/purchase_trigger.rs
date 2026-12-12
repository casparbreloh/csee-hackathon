use std::num::NonZeroU64;

use crate::{
    capture::{AppIdentity, Change, Observation, Selection},
    request_profiles::{RequestApp, RequestProfiles},
};

pub mod replay;

struct HandoffWindow(NonZeroU64);

impl Default for HandoffWindow {
    fn default() -> Self {
        Self(NonZeroU64::new(30_000).unwrap())
    }
}

impl HandoffWindow {
    fn expires_at(&self, start_ms: u64) -> u64 {
        start_ms.saturating_add(self.0.get())
    }
}

#[derive(Debug, PartialEq, Eq, serde::Serialize)]
pub struct PurchaseDecision {
    pub request_id: String,
    pub filename: String,
    pub evidence_event_ids: [String; 2],
}

#[derive(Debug, PartialEq, Eq)]
pub struct TriggerCandidate {
    pub schema_version: u32,
    pub workflow_id: &'static str,
    pub workflow_version: u32,
    pub request_id: String,
    pub evidence_event_ids: [String; 2],
    pub expires_at_ms: u64,
}

impl TriggerCandidate {
    pub fn is_stale_at(&self, now_ms: u64) -> bool {
        now_ms > self.expires_at_ms
    }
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
    decision: PurchaseDecision,
    expires_at_ms: u64,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct RequestSelection {
    id: String,
    event_id: String,
    at_ms: u64,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct FinderSelection {
    selection: Selection,
    event_id: String,
}

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct TriggerState {
    session_id: String,
    sequence: u64,
    last_event_id: String,
    granted: bool,
    app: Option<AppIdentity>,
    request: Option<RequestSelection>,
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

#[derive(Default)]
pub struct PurchaseTrigger {
    profiles: RequestProfiles,
    handoff_window: HandoffWindow,
    state: TriggerState,
}

impl PurchaseTrigger {
    pub(crate) fn replay_context(&self) -> ReplayContext {
        ReplayContext::PurchaseReplayContext {
            schema_version: 1,
            state: self.state.clone(),
        }
    }

    pub(crate) fn replay_profiles(&self) -> serde_json::Value {
        self.profiles.replay_snapshot()
    }

    pub fn with_profiles(profiles: RequestProfiles) -> Self {
        Self {
            profiles,
            ..Self::default()
        }
    }

    pub fn ingest(&mut self, event: &Observation) -> Option<PurchaseDecision> {
        self.observe(event, |_, _| {})
            .map(|matched| matched.decision)
    }

    pub fn ingest_for_handoff(
        &mut self,
        event: &Observation,
        deliver: impl FnOnce(TriggerCandidate),
    ) {
        if let Some(matched) = self.observe(event, |_, _| {}) {
            deliver(TriggerCandidate {
                schema_version: 1,
                workflow_id: "numbers-to-finder",
                workflow_version: 1,
                request_id: matched.decision.request_id,
                evidence_event_ids: matched.decision.evidence_event_ids,
                expires_at_ms: matched.expires_at_ms,
            });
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
            PurchaseOutcome::Triggered(matched.decision)
        })
    }

    fn observe(
        &mut self,
        event: &Observation,
        hold: impl FnMut(PurchaseHoldReason, &[&str]),
    ) -> Option<MatchedPurchase> {
        self.state
            .observe(event, &self.profiles, &self.handoff_window, hold)
    }
}

impl TriggerState {
    fn observe(
        &mut self,
        event: &Observation,
        profiles: &RequestProfiles,
        handoff_window: &HandoffWindow,
        mut hold: impl FnMut(PurchaseHoldReason, &[&str]),
    ) -> Option<MatchedPurchase> {
        use PurchaseHoldReason::*;

        if event.schema_version != 1 {
            self.reset_stream();
            return None;
        }
        if self.session_id != event.session_id {
            self.reset_stream();
            self.session_id.clone_from(&event.session_id);
        }
        if self.sequence.checked_add(1) != Some(event.sequence) {
            if self.sequence != 0 && self.last_event_id != event.event_id {
                hold(StreamGap, &[&self.last_event_id]);
            } else {
                hold(StreamGap, &[]);
            }
            self.reset_context();
            if event.sequence <= self.sequence {
                return None;
            }
        }
        self.sequence = event.sequence;
        self.last_event_id.clone_from(&event.event_id);

        match &event.change {
            Change::AccessibilityPermission { granted } => {
                self.granted = *granted;
                self.request = None;
                self.finder_baseline = None;
            }
            Change::AppActivated { app } => {
                if self.app.as_ref().and_then(|app| profiles.app(app)) != Some(RequestApp::Numbers)
                    || profiles.app(app) != Some(RequestApp::Finder)
                {
                    self.request = None;
                }
                self.finder_baseline = None;
                self.app = Some(app.clone());
            }
            Change::AccessibilityUnavailable { app, .. } if self.app.as_ref() == Some(app) => {
                self.request = None;
                self.finder_baseline = None;
            }
            Change::SelectionChanged {
                app,
                window_title,
                selection,
            } if self.granted && self.app.as_ref() == Some(app) => match profiles.app(app) {
                Some(RequestApp::Numbers) => {
                    self.request = None;
                    let title = window_title.as_deref()?;
                    if !profiles.numbers_window(title) {
                        return None;
                    }
                    if *selection == Selection::Unknown {
                        hold(UnknownSelection, &[]);
                    }
                    if let Some(id) = profiles.numbers_id(selection) {
                        self.request = Some(RequestSelection {
                            id: id.to_owned(),
                            event_id: event.event_id.clone(),
                            at_ms: event.observed_at_ms,
                        });
                    }
                }
                Some(RequestApp::Finder) => {
                    if !window_title
                        .as_deref()
                        .is_some_and(|title| profiles.finder_window(title))
                    {
                        if self.finder_baseline.take().is_some() {
                            self.request = None;
                        }
                        return None;
                    }
                    let request = self.request.as_ref()?;
                    let expires_at_ms = handoff_window.expires_at(request.at_ms);
                    if !(request.at_ms..=expires_at_ms).contains(&event.observed_at_ms) {
                        hold(ExpiredRequest, &[&request.event_id]);
                        self.request = None;
                        return None;
                    }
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
                    let matches_request = profiles.finder_id(filename) == Some(request.id.as_str());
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
                    if !matches_request {
                        hold(IdMismatch, &evidence);
                        return None;
                    }
                    let request = self.request.take()?;
                    return Some(MatchedPurchase {
                        decision: PurchaseDecision {
                            request_id: request.id,
                            filename: filename.clone(),
                            evidence_event_ids: [request.event_id, event.event_id.clone()],
                        },
                        expires_at_ms,
                    });
                }
                Some(RequestApp::Mail) | None => {}
            },
            _ => {}
        }
        None
    }

    fn reset_stream(&mut self) {
        self.session_id.clear();
        self.sequence = 0;
        self.last_event_id.clear();
        self.reset_context();
    }

    fn reset_context(&mut self) {
        self.granted = false;
        self.app = None;
        self.request = None;
        self.finder_baseline = None;
    }
}
