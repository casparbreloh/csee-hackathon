use std::{
    collections::{HashMap, HashSet},
    io,
};

use serde::{Deserialize, Serialize};

use crate::{
    capture::Observation,
    decision_step::{DecisionOutcome, DecisionProvider, DecisionRecord, Evidence, HoldReason},
};

use self::config::{GateCheck, Path};

mod config;

pub use crate::app_profiles::{NamedSignal, SignalValue};
pub use config::Workflow;
pub(crate) use config::WorkflowLabels;

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SignalFrame {
    pub event: EventStamp,
    pub signals: Vec<NamedSignal>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct EventStamp {
    pub schema_version: u32,
    pub session_id: String,
    pub sequence: u64,
    pub event_id: String,
    pub observed_at_ms: u64,
}

impl From<&Observation> for EventStamp {
    fn from(event: &Observation) -> Self {
        Self {
            schema_version: event.schema_version,
            session_id: event.session_id.clone(),
            sequence: event.sequence,
            event_id: event.event_id.clone(),
            observed_at_ms: event.observed_at_ms,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct TriggerCandidate {
    pub schema_version: u32,
    pub workflow_id: String,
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

pub struct WorkflowEngine {
    workflow: Workflow,
    stream: Stream,
    pending: Option<Binding>,
    decisions: DecisionMode,
}

#[derive(Default)]
pub enum DecisionMode {
    #[default]
    Disabled,
    Recorded(DecisionRecord),
    Live(Box<dyn DecisionProvider>),
}

#[derive(Default)]
struct Stream {
    session_id: String,
    sequence: u64,
    seen: HashSet<String>,
    last_event_id: String,
}

pub(crate) struct Advance {
    pub accept: bool,
    pub reset: bool,
    pub gap: Option<Option<String>>,
}

#[derive(Clone, Deserialize, Serialize)]
pub(crate) struct Checkpoint {
    session_id: String,
    sequence: u64,
    last_event_id: String,
    request: Option<BoundItem>,
}

impl Checkpoint {
    pub(crate) fn position(&self) -> (&str, u64) {
        (&self.session_id, self.sequence)
    }
}

#[derive(Clone, Deserialize, Serialize)]
pub(crate) struct BoundItem {
    pub id: String,
    pub event_id: String,
    at_ms: u64,
}

struct Binding {
    item: BoundItem,
    expires_at_ms: u64,
    gate: usize,
}

pub(crate) enum Check {
    Ignored,
    Progressed,
    Mismatch,
    Triggered(TriggerCandidate),
}

pub(crate) enum Transition<'a> {
    Reset,
    Expired(&'a str),
    Bound {
        event: &'a str,
        waiting: &'a str,
    },
    Checking {
        event: &'a str,
        signal: &'a str,
    },
    Selected {
        signal: &'a str,
        branch: &'a str,
        evidence: &'a [String],
        continues: bool,
    },
    Held {
        signal: &'a str,
        reason: HoldReason,
        event: &'a str,
    },
    Waiting {
        signal: &'a str,
        event: &'a str,
    },
    Mismatch {
        signal: &'a str,
        event: &'a str,
        matching: bool,
    },
    Candidate(&'a TriggerCandidate),
}

impl WorkflowEngine {
    pub fn new(workflow: Workflow) -> Self {
        Self {
            workflow,
            stream: Stream::default(),
            pending: None,
            decisions: DecisionMode::Disabled,
        }
    }

    pub fn with_decisions(mut self, decisions: DecisionMode) -> Self {
        self.decisions = decisions;
        self
    }

    pub async fn ingest(&mut self, frame: &SignalFrame) -> io::Result<Option<TriggerCandidate>> {
        self.ingest_with_progress(frame, |_| {}).await
    }

    pub(crate) async fn ingest_with_progress(
        &mut self,
        frame: &SignalFrame,
        mut progress: impl FnMut(Transition<'_>),
    ) -> io::Result<Option<TriggerCandidate>> {
        let event = &frame.event;
        let mut signals = HashMap::new();
        if frame.signals.iter().any(|signal| {
            signal.observation_id != event.event_id
                || signal.observed_at_ms != event.observed_at_ms
                || signal.name.trim().is_empty()
                || signals
                    .insert(signal.name.as_str(), signal.value.as_ref())
                    .is_some()
        }) {
            self.clear_binding();
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid named signals for observation frame",
            ));
        }
        let advance = self.advance(event);
        if advance.reset {
            progress(Transition::Reset);
        }
        if !advance.accept {
            return Ok(None);
        }
        if let Some(binding) = self.expire_at(event.observed_at_ms) {
            progress(Transition::Expired(&binding.event_id));
        }
        if let Some((name, value)) = signals.get_key_value(self.workflow.bind_signal.as_str()) {
            self.push(event, name, *value);
            if self.pending.is_some() {
                progress(Transition::Bound {
                    event: &event.event_id,
                    waiting: self.expected_signal(0),
                });
            } else {
                progress(Transition::Reset);
            }
        }
        while let Some(binding) = &self.pending {
            let gate = self.workflow.gates.get(binding.gate);
            let expected = gate.map_or(&self.workflow.match_signal, |gate| &gate.signal);
            let Some((name, value)) = signals.get_key_value(expected.as_str()) else {
                break;
            };
            if let Some(GateCheck::Decide { decision, paths }) = gate.map(|gate| &gate.check) {
                let evidence: Vec<_> = frame
                    .signals
                    .iter()
                    .filter(|signal| decision.requires(&signal.name))
                    .map(|signal| Evidence {
                        id: signal.observation_id.clone(),
                        signal: signal.name.clone(),
                        value: signal.value.clone(),
                    })
                    .collect();
                progress(Transition::Checking {
                    event: &event.event_id,
                    signal: name,
                });
                let outcome = match &self.decisions {
                    DecisionMode::Disabled => {
                        DecisionOutcome::Hold(crate::decision_step::HoldReason::Disabled)
                    }
                    DecisionMode::Recorded(record) => decision.replay(&evidence, record),
                    DecisionMode::Live(provider) => {
                        decision.evaluate(&evidence, Some(provider.as_ref())).await
                    }
                };
                match outcome {
                    DecisionOutcome::Selected {
                        branch,
                        evidence_ids,
                    } => {
                        let continues = paths.get(&branch) == Some(&Path::Continue);
                        progress(Transition::Selected {
                            signal: name,
                            branch: &branch,
                            evidence: &evidence_ids,
                            continues,
                        });
                        if continues {
                            let next = binding.gate + 1;
                            self.pending.as_mut().unwrap().gate = next;
                            progress(Transition::Waiting {
                                signal: self.expected_signal(next),
                                event: &event.event_id,
                            });
                            continue;
                        }
                    }
                    DecisionOutcome::Hold(reason) => progress(Transition::Held {
                        signal: name,
                        reason,
                        event: &event.event_id,
                    }),
                }
                self.clear_binding();
                break;
            }
            let matching = gate.is_none();
            match self.push(event, name, *value) {
                Check::Triggered(candidate) => {
                    progress(Transition::Candidate(&candidate));
                    return Ok(Some(candidate));
                }
                Check::Progressed => {
                    let next = self.pending.as_ref().unwrap().gate;
                    progress(Transition::Waiting {
                        signal: self.expected_signal(next),
                        event: &event.event_id,
                    });
                }
                Check::Mismatch => {
                    progress(Transition::Mismatch {
                        signal: name,
                        event: &event.event_id,
                        matching,
                    });
                    break;
                }
                Check::Ignored => break,
            }
        }
        Ok(None)
    }

    pub(crate) fn awaiting(&self) -> Option<&str> {
        self.pending
            .as_ref()
            .map(|binding| self.expected_signal(binding.gate))
    }

    fn expected_signal(&self, gate: usize) -> &str {
        self.workflow
            .gates
            .get(gate)
            .map_or(&self.workflow.match_signal, |gate| &gate.signal)
    }

    pub(crate) fn continues_with(&self, event: &Observation) -> bool {
        event.schema_version == 1
            && (self.stream.sequence == 0 || event.session_id == self.stream.session_id)
            && self.stream.sequence.checked_add(1) == Some(event.sequence)
    }

    pub(crate) fn checkpoint(&self) -> Checkpoint {
        Checkpoint {
            session_id: self.stream.session_id.clone(),
            sequence: self.stream.sequence,
            last_event_id: self.stream.last_event_id.clone(),
            request: self.binding().cloned(),
        }
    }

    pub(crate) fn restore(&mut self, checkpoint: Checkpoint) {
        let mut seen = HashSet::new();
        if checkpoint.sequence != 0 {
            seen.insert(checkpoint.last_event_id.clone());
        }
        if let Some(item) = &checkpoint.request {
            seen.insert(item.event_id.clone());
        }
        self.stream = Stream {
            session_id: checkpoint.session_id,
            sequence: checkpoint.sequence,
            last_event_id: checkpoint.last_event_id,
            seen,
        };
        self.pending = checkpoint.request.map(|item| self.bind(item));
    }

    fn bind(&self, item: BoundItem) -> Binding {
        Binding {
            expires_at_ms: item.at_ms.saturating_add(self.workflow.window_ms.get()),
            item,
            gate: 0,
        }
    }

    pub(crate) fn advance(&mut self, event: &EventStamp) -> Advance {
        if event.schema_version != 1 {
            self.clear_binding();
            return Advance {
                accept: false,
                reset: true,
                gap: None,
            };
        }

        let session_changed = self.stream.session_id != event.session_id;
        if session_changed {
            self.stream = Stream {
                session_id: event.session_id.clone(),
                ..Stream::default()
            };
        }
        let duplicate = self.stream.seen.contains(&event.event_id);
        let discontinuity =
            self.stream.sequence.checked_add(1) != Some(event.sequence) || duplicate;
        let gap = discontinuity.then(|| {
            (self.stream.sequence != 0 && self.stream.last_event_id != event.event_id)
                .then(|| self.stream.last_event_id.clone())
        });
        let reset = session_changed || discontinuity;
        if reset {
            self.clear_binding();
        }
        let accept = !duplicate && event.sequence > self.stream.sequence;
        if accept {
            self.stream.sequence = event.sequence;
            self.stream.last_event_id.clone_from(&event.event_id);
            self.stream.seen.insert(event.event_id.clone());
        }
        Advance { accept, reset, gap }
    }

    pub(crate) fn clear_binding(&mut self) {
        self.pending = None;
    }

    pub(crate) fn binding(&self) -> Option<&BoundItem> {
        self.pending.as_ref().map(|binding| &binding.item)
    }

    pub(crate) fn expire_at(&mut self, now_ms: u64) -> Option<BoundItem> {
        if self
            .pending
            .as_ref()
            .is_some_and(|binding| !(binding.item.at_ms..=binding.expires_at_ms).contains(&now_ms))
        {
            return self.pending.take().map(|binding| binding.item);
        }
        None
    }

    pub(crate) fn push(
        &mut self,
        event: &EventStamp,
        name: &str,
        value: Option<&SignalValue>,
    ) -> Check {
        if name == self.workflow.bind_signal {
            self.pending = match value {
                Some(SignalValue::Text(id)) if !id.trim().is_empty() => {
                    Some(self.bind(BoundItem {
                        id: id.clone(),
                        event_id: event.event_id.clone(),
                        at_ms: event.observed_at_ms,
                    }))
                }
                _ => None,
            };
            return Check::Progressed;
        }
        self.expire_at(event.observed_at_ms);
        let Some(binding) = self.pending.as_mut() else {
            return Check::Ignored;
        };
        if let Some(gate) = self.workflow.gates.get(binding.gate) {
            if name != gate.signal {
                return Check::Ignored;
            }
            let GateCheck::Branch {
                equals,
                on_match,
                otherwise,
            } = &gate.check
            else {
                return Check::Ignored;
            };
            let path = match value {
                None => Path::Hold,
                Some(value) if value == equals => *on_match,
                Some(_) => *otherwise,
            };
            if path == Path::Continue {
                binding.gate += 1;
                return Check::Progressed;
            }
            return Check::Mismatch;
        }
        if name != self.workflow.match_signal || binding.item.event_id == event.event_id {
            return Check::Ignored;
        }
        if !matches!(value, Some(SignalValue::Text(id)) if *id == binding.item.id) {
            return Check::Mismatch;
        }
        let binding = self.pending.take().unwrap();
        Check::Triggered(TriggerCandidate {
            schema_version: 1,
            workflow_id: self.workflow.id.clone(),
            workflow_version: self.workflow.version,
            request_id: binding.item.id,
            evidence_event_ids: [binding.item.event_id, event.event_id.clone()],
            expires_at_ms: binding.expires_at_ms,
        })
    }
}
