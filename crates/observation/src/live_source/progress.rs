use serde::Serialize;

use crate::{
    decision_step::HoldReason,
    event_workflow::{Transition, WorkflowLabels},
};

const STEP_LIMIT: usize = 24;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ProgressState {
    Watching,
    Pending,
    Held,
    Candidate,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct WorkflowProgress {
    pub title: String,
    pub rule: String,
    pub workflow_version: u32,
    pub state: ProgressState,
    pub steps: Vec<ProgressStep>,
    pub sequence: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ProgressStep {
    pub key: String,
    pub label: String,
    pub diagnostic: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    pub evidence: Vec<String>,
}

impl WorkflowProgress {
    pub(crate) fn watching(title: String, rule: String, workflow_version: u32) -> Self {
        Self {
            title,
            rule,
            workflow_version,
            state: ProgressState::Watching,
            steps: vec![],
            sequence: 0,
        }
    }

    pub(crate) fn clear(&mut self) {
        self.steps.clear();
        self.state = ProgressState::Watching;
    }

    pub(crate) fn retain_start(&mut self) {
        self.steps.truncate(1);
    }

    pub(crate) fn note(&mut self, note: impl Into<String>) {
        if let Some(step) = self.steps.last_mut() {
            step.note = Some(note.into());
        }
    }

    pub(crate) fn step(
        &mut self,
        state: ProgressState,
        label: &str,
        diagnostic: &str,
        evidence: &[String],
    ) {
        self.sequence += 1;
        self.state = state;
        if self.steps.len() == STEP_LIMIT {
            self.steps.remove(0);
        }
        self.steps.push(ProgressStep {
            key: self.sequence.to_string(),
            label: label.into(),
            diagnostic: diagnostic.into(),
            branch: None,
            note: None,
            evidence: evidence.to_vec(),
        });
    }

    pub(crate) fn reset(&mut self) -> bool {
        if self.steps.is_empty() {
            return false;
        }
        self.clear();
        true
    }

    pub(crate) fn apply(&mut self, labels: &WorkflowLabels, transition: Transition<'_>) -> bool {
        use ProgressState::*;

        let waiting = |signal: &str| {
            labels
                .waiting
                .get(signal)
                .map_or("Waiting for evidence", String::as_str)
        };
        match transition {
            Transition::Reset => return self.reset(),
            Transition::Expired(id) => self.step(Held, "Request expired", "expire", &[id.into()]),
            Transition::Bound {
                event,
                waiting: signal,
            } => {
                self.steps.clear();
                self.step(Pending, waiting(signal), signal, &[event.into()]);
            }
            Transition::Checking { event, signal } => self.step(
                Pending,
                labels
                    .checking
                    .get(signal)
                    .map_or("Checking evidence", String::as_str),
                "checking",
                &[event.into()],
            ),
            Transition::Selected {
                signal,
                branch,
                evidence,
                continues,
            } => {
                let (state, fallback) = if continues {
                    (Pending, "Decision accepted")
                } else {
                    (Held, "Workflow held")
                };
                self.step(
                    state,
                    labels.branches.get(branch).map_or(fallback, String::as_str),
                    signal,
                    evidence,
                );
                if let Some(step) = self.steps.last_mut() {
                    step.branch = Some(branch.into());
                }
            }
            Transition::Held {
                signal,
                reason,
                event,
            } => self.step(Held, hold_label(reason), signal, &[event.into()]),
            Transition::Waiting { signal, event } => {
                self.step(Pending, waiting(signal), signal, &[event.into()])
            }
            Transition::Mismatch {
                signal,
                event,
                matching,
            } => {
                let (state, label) = if matching {
                    (Pending, "Selected item does not match")
                } else {
                    (Held, "Waiting for qualifying evidence")
                };
                self.step(state, label, signal, &[event.into()]);
            }
            Transition::Candidate {
                candidate,
                bind_fact,
            } => {
                if bind_fact.is_some() {
                    self.steps.clear();
                }
                self.step(
                    Candidate,
                    "Candidate ready",
                    "emit",
                    &candidate.evidence_event_ids,
                );
                self.note("Nothing was changed.");
            }
        }
        true
    }
}

fn hold_label(reason: HoldReason) -> &'static str {
    match reason {
        HoldReason::Disabled => "Decision is disabled",
        HoldReason::MissingEvidence => "Not enough evidence to decide",
        HoldReason::InvalidEvidence => "Decision evidence was invalid",
        HoldReason::Unavailable => "Decision was unavailable",
        HoldReason::Timeout => "Decision timed out",
        HoldReason::InvalidResponse => "Decision response was invalid",
        HoldReason::Abstained => "Could not choose a path",
    }
}
