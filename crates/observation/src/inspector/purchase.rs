use crate::{
    capture::Observation,
    purchase_trigger::{
        PurchaseHold, PurchaseHoldReason, PurchaseOutcome, PurchaseTrigger, ReplayContext,
    },
    request_profiles::RequestProfiles,
};

use super::workflow::Progress;
use crate::live_source::ProgressState;

#[derive(Clone, serde::Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub(super) enum PurchaseDiagnostic {
    Triggered {
        evidence_event_ids: [String; 2],
    },
    Held {
        reason: PurchaseHoldReason,
        evidence_event_ids: Vec<String>,
    },
}

pub(super) struct PurchaseDiagnostics {
    trigger: PurchaseTrigger,
    session_id: String,
    last_hold: Option<PurchaseHoldReason>,
    bound_event: Option<String>,
    pub progress: Progress,
}

impl PurchaseDiagnostics {
    pub fn new(profiles: RequestProfiles) -> Self {
        Self {
            trigger: PurchaseTrigger::with_profiles(profiles),
            session_id: String::new(),
            last_hold: None,
            bound_event: None,
            progress: Progress::watching("Numbers → Finder".into(), "numbers-to-finder".into(), 1),
        }
    }

    pub fn replay_context(&self) -> ReplayContext {
        self.trigger.replay_context()
    }

    pub fn replay_profiles(&self) -> serde_json::Value {
        self.trigger.replay_profiles()
    }

    pub fn ingest(&mut self, observation: &Observation) -> Option<PurchaseDiagnostic> {
        if self.session_id != observation.session_id {
            self.session_id.clone_from(&observation.session_id);
            self.last_hold = None;
            self.bound_event = None;
            self.progress.clear();
        }
        let outcome = self.trigger.ingest_with_diagnostics(observation);
        let pending = self.trigger.pending_request();
        if let Some((id, event)) = pending
            && self.bound_event.as_deref() != Some(event)
        {
            self.bound_event = Some(event.into());
            self.last_hold = None;
            self.progress.clear();
            self.progress.step(
                ProgressState::Pending,
                "Waiting for the matching file",
                "bind_item_id",
                &[event.into()],
            );
            self.progress
                .note(format!("Selecting {id} in Numbers started this run."));
        }
        match outcome {
            PurchaseOutcome::Triggered(decision) => {
                self.last_hold = None;
                self.bound_event = None;
                self.progress.retain_start();
                self.progress.step(
                    ProgressState::Pending,
                    &format!("Matched {} across Numbers and Finder", decision.request_id),
                    "match_item_id",
                    &decision.evidence_event_ids,
                );
                self.progress.step(
                    ProgressState::Candidate,
                    "Candidate ready",
                    "emit",
                    &decision.evidence_event_ids,
                );
                self.progress.note("Nothing was changed.");
                Some(PurchaseDiagnostic::Triggered {
                    evidence_event_ids: decision.evidence_event_ids,
                })
            }
            PurchaseOutcome::Held(hold) => {
                if self.bound_event.is_some() && hold.reason != PurchaseHoldReason::StreamGap {
                    self.progress.retain_start();
                } else {
                    self.progress.clear();
                }
                let mut evidence = hold.evidence_event_ids.clone();
                if !evidence.contains(&hold.observation_event_id) {
                    evidence.push(hold.observation_event_id.clone());
                }
                self.progress
                    .step(ProgressState::Held, hold_label(&hold), "hold", &evidence);
                if pending.is_none() {
                    self.bound_event = None;
                }
                if self.last_hold == Some(hold.reason) {
                    return None;
                }
                self.last_hold = Some(hold.reason);
                Some(PurchaseDiagnostic::Held {
                    reason: hold.reason,
                    evidence_event_ids: hold.evidence_event_ids,
                })
            }
            PurchaseOutcome::Ignored => {
                if pending.is_none() && self.bound_event.take().is_some() {
                    self.last_hold = None;
                    self.progress.clear();
                }
                None
            }
        }
    }
}

fn hold_label(hold: &PurchaseHold) -> &'static str {
    match hold.reason {
        PurchaseHoldReason::UnknownSelection => "Selection is unknown",
        PurchaseHoldReason::AlreadySelectedMatchingFile => "Matching file already selected",
        PurchaseHoldReason::IdMismatch => "Request and file IDs differ",
        PurchaseHoldReason::ExpiredRequest => "Request expired",
        PurchaseHoldReason::StreamGap => "Stream gap",
    }
}
