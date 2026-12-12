use std::{io, sync::Mutex, time::Duration};

use serde::Serialize;
use tokio::sync::broadcast;

use crate::{
    decision_step::HoldReason,
    event_workflow::{DecisionMode, SignalFrame, Transition, Workflow, WorkflowEngine},
};

#[derive(Clone, Serialize)]
pub(super) struct Progress {
    title: String,
    rule: String,
    workflow_version: u32,
    pub(super) state: &'static str,
    steps: Vec<Step>,
    sequence: u64,
}

#[derive(Clone, Serialize)]
struct Step {
    key: String,
    label: String,
    diagnostic: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    branch: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    note: Option<String>,
    evidence: Vec<String>,
}

pub(super) struct WorkflowFeed {
    snapshot: Mutex<Option<Progress>>,
    updates: broadcast::Sender<Progress>,
}

impl Default for WorkflowFeed {
    fn default() -> Self {
        Self {
            snapshot: Mutex::default(),
            updates: broadcast::channel(32).0,
        }
    }
}

impl WorkflowFeed {
    pub(super) fn subscribe(&self) -> (Option<Progress>, broadcast::Receiver<Progress>) {
        let snapshot = self.snapshot.lock().expect("workflow progress lock");
        (snapshot.clone(), self.updates.subscribe())
    }

    pub(super) async fn run(
        &self,
        mut workflow: Workflow,
        decisions: DecisionMode,
        frames: impl IntoIterator<Item = SignalFrame>,
        interval: Duration,
    ) -> io::Result<()> {
        let labels = std::mem::take(&mut workflow.labels);
        let mut current = Progress::watching(
            labels.title.unwrap_or_else(|| workflow.id.clone()),
            workflow.id.clone(),
            workflow.version,
        );
        {
            let mut snapshot = self.snapshot.lock().expect("workflow progress lock");
            if snapshot.is_some() {
                return Err(io::Error::other(
                    "the Inspector already has a workflow replay",
                ));
            }
            *snapshot = Some(current.clone());
            let _ = self.updates.send(current.clone());
        }
        let mut engine = WorkflowEngine::new(workflow).with_decisions(decisions);
        for frame in frames {
            if !interval.is_zero() {
                tokio::time::sleep(interval).await;
            }
            let result = engine
                .ingest_with_progress(&frame, |transition| {
                    let waiting = |signal: &str| {
                        labels
                            .waiting
                            .get(signal)
                            .map_or("Waiting for evidence", String::as_str)
                    };
                    match transition {
                        Transition::Reset => {
                            if current.steps.is_empty() {
                                return;
                            }
                            current.steps.clear();
                            current.state = "watching";
                        }
                        Transition::Expired(id) => {
                            current.step("held", "Request expired", "expire", &[id.into()])
                        }
                        Transition::Bound {
                            event,
                            waiting: signal,
                        } => {
                            current.steps.clear();
                            current.step("pending", waiting(signal), signal, &[event.into()]);
                        }
                        Transition::Checking { event, signal } => current.step(
                            "pending",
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
                            let state = if continues { "pending" } else { "held" };
                            let fallback = if continues {
                                "Decision accepted"
                            } else {
                                "Workflow held"
                            };
                            current.step(
                                state,
                                labels.branches.get(branch).map_or(fallback, String::as_str),
                                signal,
                                evidence,
                            );
                            current.steps.last_mut().unwrap().branch = Some(branch.into());
                        }
                        Transition::Held {
                            signal,
                            reason,
                            event,
                        } => current.step("held", hold_label(reason), signal, &[event.into()]),
                        Transition::Waiting { signal, event } => {
                            current.step("pending", waiting(signal), signal, &[event.into()])
                        }
                        Transition::Mismatch {
                            signal,
                            event,
                            matching,
                        } => {
                            let label = if matching {
                                "Selected item does not match"
                            } else {
                                "Waiting for qualifying evidence"
                            };
                            current.step(
                                if matching { "pending" } else { "held" },
                                label,
                                signal,
                                &[event.into()],
                            );
                        }
                        Transition::Candidate(candidate) => {
                            current.step(
                                "candidate",
                                "Candidate ready",
                                "emit",
                                &candidate.evidence_event_ids,
                            );
                            current.note("Nothing was changed.");
                        }
                    }
                    self.publish(&current);
                })
                .await;
            if let Err(error) = result {
                current.step("held", "Replay input could not be processed", "input", &[]);
                self.publish(&current);
                return Err(error);
            }
        }
        if current.state == "pending" {
            current.step("held", "Replay ended before a match", "end", &[]);
            self.publish(&current);
        }
        Ok(())
    }

    fn publish(&self, current: &Progress) {
        let mut snapshot = self.snapshot.lock().expect("workflow progress lock");
        *snapshot = Some(current.clone());
        let _ = self.updates.send(current.clone());
    }
}

impl Progress {
    pub(super) fn watching(title: String, rule: String, workflow_version: u32) -> Self {
        Self {
            title,
            rule,
            workflow_version,
            state: "watching",
            steps: vec![],
            sequence: 0,
        }
    }

    pub(super) fn clear(&mut self) {
        self.steps.clear();
        self.state = "watching";
    }

    pub(super) fn retain_start(&mut self) {
        self.steps.truncate(1);
    }

    pub(super) fn note(&mut self, note: impl Into<String>) {
        self.steps.last_mut().unwrap().note = Some(note.into());
    }

    pub(super) fn step(
        &mut self,
        state: &'static str,
        label: &str,
        diagnostic: &str,
        evidence: &[String],
    ) {
        self.sequence += 1;
        self.state = state;
        if self.steps.len() == 24 {
            self.steps.remove(0);
        }
        self.steps.push(Step {
            key: self.sequence.to_string(),
            label: label.into(),
            diagnostic: diagnostic.into(),
            branch: None,
            note: None,
            evidence: evidence.to_vec(),
        });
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
