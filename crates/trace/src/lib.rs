pub mod recording;
pub mod replay_inputs;

use serde::{Deserialize, Serialize};
use std::{
    collections::VecDeque,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering::Relaxed},
    },
    time::{Instant, SystemTime, UNIX_EPOCH},
};
use uuid::Uuid;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cause {
    pub session_id: String,
    pub cursor: u64,
    pub observation_id: String,
    pub evidence_event_ids: [String; 2],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    Workflow,
    Learned,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    NoTemplate,
    InvalidEvidence,
    Duplicate,
    Expired,
    Interrupted,
    Superseded,
    AwaitingFocus,
    ContextUnavailable,
    ContextChanged,
    NoOffer,
    DecisionFailed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Presentation {
    Shown,
    Tab,
    Esc,
    Expired,
    Interrupted,
    Unavailable,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    Precheck,
    Write,
    ReadBack,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResultKind {
    Passed,
    Rejected,
    Error,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Input {
    pub title: String,
    pub observation_id: Option<String>,
    pub seen: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Watch {
    pub key: String,
    pub title: String,
    pub source: Source,
    pub status: String,
    pub inputs: Vec<Input>,
    pub next: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Fact {
    Watch {
        #[serde(flatten)]
        watch: Watch,
    },
    WatchCleared {
        key: String,
    },
    Inputs {
        key: String,
        inputs: Vec<Input>,
    },
    Matched {
        workflow: String,
    },
    Proposed {
        source: Source,
    },
    Held {
        reason: Reason,
    },
    Dropped {
        reason: Reason,
    },
    Preparing,
    Prepared,
    Ready {
        app: String,
        effects: usize,
    },
    Presentation {
        action: Presentation,
    },
    Acceptance {
        result: ResultKind,
    },
    Effect {
        index: usize,
        stage: Stage,
        result: ResultKind,
    },
    ExecutionFinished {
        verified: bool,
    },
    Gap {
        missed: u64,
        reason: Gap,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Gap {
    ProducerBusy,
    Retention,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Event {
    pub emitter: Emitter,
    pub run_id: String,
    pub sequence: u64,
    pub elapsed_us: u64,
    pub attempt_id: Option<u64>,
    pub cause: Option<Arc<Cause>>,
    pub agent_trace_id: Option<String>,
    pub fact: Fact,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Emitter {
    Observation,
    Agent,
    Desktop,
    Collector,
}

pub struct Collector(Producer);

#[derive(Clone)]
pub struct Producer(Arc<Stream>);

struct Stream {
    run_id: String,
    attempts: AtomicU64,
    missed: AtomicU64,
    started: Instant,
    started_unix_us: u64,
    capacity: usize,
    buffer: Mutex<Buffer>,
}

#[derive(Default)]
struct Buffer {
    sequence: u64,
    events: VecDeque<Event>,
}

#[derive(Clone)]
pub struct Attempt {
    producer: Producer,
    id: u64,
    cause: Option<Arc<Cause>>,
}

impl std::fmt::Debug for Attempt {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_tuple("Attempt").field(&self.id).finish()
    }
}

impl PartialEq for Attempt {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id && Arc::ptr_eq(&self.producer.0, &other.producer.0)
    }
}

impl Eq for Attempt {}

#[derive(Clone)]
pub struct Subscription {
    producer: Producer,
    next: u64,
}

impl Collector {
    pub fn new(capacity: usize) -> Self {
        assert!(capacity > 0);
        Self(Producer(Arc::new(Stream {
            run_id: Uuid::new_v4().simple().to_string(),
            attempts: AtomicU64::new(0),
            missed: AtomicU64::new(0),
            started: Instant::now(),
            started_unix_us: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_micros() as u64,
            capacity,
            buffer: Mutex::new(Buffer {
                events: VecDeque::with_capacity(capacity),
                ..Buffer::default()
            }),
        })))
    }

    pub fn producer(&self) -> Producer {
        self.0.clone()
    }

    pub fn subscribe(&self) -> Subscription {
        Subscription {
            producer: self.producer(),
            next: 1,
        }
    }
}

impl Producer {
    pub fn attempt(&self, cause: Cause) -> Attempt {
        self.open_attempt(Some(Arc::new(cause)))
    }

    pub fn attempt_without_cause(&self) -> Attempt {
        self.open_attempt(None)
    }

    fn open_attempt(&self, cause: Option<Arc<Cause>>) -> Attempt {
        Attempt {
            producer: self.clone(),
            id: self.0.attempts.fetch_add(1, Relaxed) + 1,
            cause,
        }
    }

    pub fn watch(&self, emitter: Emitter, watch: Watch) {
        self.emit_watch(emitter, Fact::Watch { watch });
    }

    pub fn clear_watch(&self, emitter: Emitter, key: String) {
        self.emit_watch(emitter, Fact::WatchCleared { key });
    }

    fn emit_watch(&self, emitter: Emitter, fact: Fact) {
        self.0.emit(emitter, fact, |_| {});
    }
}

impl Attempt {
    pub fn id(&self) -> u64 {
        self.id
    }

    pub fn emit(&self, emitter: Emitter, fact: Fact, agent_trace_id: Option<&str>) {
        self.producer.0.emit(emitter, fact, |event| {
            event.attempt_id = Some(self.id);
            event.cause = self.cause.clone();
            event.agent_trace_id = agent_trace_id.map(str::to_owned);
        });
    }
}

impl Stream {
    fn emit(&self, emitter: Emitter, fact: Fact, annotate: impl FnOnce(&mut Event)) {
        let Ok(mut buffer) = self.buffer.try_lock() else {
            self.missed.fetch_add(1, Relaxed);
            return;
        };
        self.flush_gap(&mut buffer);
        let mut event = self.event(buffer.sequence + 1, emitter, fact);
        annotate(&mut event);
        self.push(&mut buffer, event);
    }

    fn event(&self, sequence: u64, emitter: Emitter, fact: Fact) -> Event {
        Event {
            emitter,
            run_id: self.run_id.clone(),
            sequence,
            elapsed_us: self.started.elapsed().as_micros() as u64,
            attempt_id: None,
            cause: None,
            agent_trace_id: None,
            fact,
        }
    }

    fn push(&self, buffer: &mut Buffer, event: Event) {
        if buffer.events.len() == self.capacity {
            buffer.events.pop_front();
        }
        buffer.sequence = event.sequence;
        buffer.events.push_back(event);
    }

    fn flush_gap(&self, buffer: &mut Buffer) {
        let missed = self.missed.swap(0, Relaxed);
        if missed > 0 {
            self.push(
                buffer,
                self.event(
                    buffer.sequence + 1,
                    Emitter::Collector,
                    Fact::Gap {
                        missed,
                        reason: Gap::ProducerBusy,
                    },
                ),
            );
        }
    }
}

impl Subscription {
    pub fn run_id(&self) -> &str {
        &self.producer.0.run_id
    }

    pub fn read(&mut self) -> Vec<Event> {
        let stream = &self.producer.0;
        let mut buffer = stream.buffer.lock().unwrap();
        stream.flush_gap(&mut buffer);
        let Some(first) = buffer.events.front() else {
            return Vec::new();
        };
        let mut batch = Vec::new();
        if self.next < first.sequence {
            let mut gap = stream.event(
                first.sequence - 1,
                Emitter::Collector,
                Fact::Gap {
                    missed: first.sequence - self.next,
                    reason: Gap::Retention,
                },
            );
            gap.elapsed_us = first.elapsed_us;
            batch.push(gap);
        }
        batch.extend(
            buffer
                .events
                .iter()
                .skip(self.next.saturating_sub(first.sequence) as usize)
                .cloned(),
        );
        self.next = buffer.sequence + 1;
        batch
    }
}
