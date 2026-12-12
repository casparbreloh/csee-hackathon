use crate::{
    capture::Observation,
    purchase_trigger::{PurchaseHoldReason, PurchaseOutcome, PurchaseTrigger, ReplayContext},
    request_profiles::RequestProfiles,
};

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
}

impl PurchaseDiagnostics {
    pub fn new(profiles: RequestProfiles) -> Self {
        Self {
            trigger: PurchaseTrigger::with_profiles(profiles),
            session_id: String::new(),
            last_hold: None,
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
        }
        match self.trigger.ingest_with_diagnostics(observation) {
            PurchaseOutcome::Triggered(decision) => {
                self.last_hold = None;
                Some(PurchaseDiagnostic::Triggered {
                    evidence_event_ids: decision.evidence_event_ids,
                })
            }
            PurchaseOutcome::Held(hold) if self.last_hold != Some(hold.reason) => {
                self.last_hold = Some(hold.reason);
                Some(PurchaseDiagnostic::Held {
                    reason: hold.reason,
                    evidence_event_ids: hold.evidence_event_ids,
                })
            }
            PurchaseOutcome::Held(_) | PurchaseOutcome::Ignored => None,
        }
    }
}
