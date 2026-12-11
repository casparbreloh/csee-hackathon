use std::{error::Error, io::Read};

use serde::{Deserialize, Serialize};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rollout {
    version: u64,
    workflow_id: String,
    rollout_id: String,
    provenance: String,
    #[serde(rename = "recording")]
    _recording: (),
    viewport: Viewport,
    expected_receipt: String,
    operator_feedback: String,
    events: Vec<Event>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Viewport {
    width: u64,
    height: u64,
}

#[derive(Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
enum Event {
    Click {
        t_ms: u64,
        node_id: String,
        target: String,
        x: u64,
        y: u64,
    },
    Observe {
        t_ms: u64,
        node_id: String,
        target: String,
    },
}

impl Event {
    fn time_ms(&self) -> u64 {
        match self {
            Self::Click { t_ms, .. } | Self::Observe { t_ms, .. } => *t_ms,
        }
    }
}

#[derive(Serialize)]
pub struct Replay<'a> {
    source: Source<'a>,
    events: &'a [Event],
}

#[derive(Serialize)]
struct Source<'a> {
    provider: &'static str,
    workflow_id: &'a str,
    rollout_id: &'a str,
    provenance: &'a str,
}

#[derive(Serialize)]
pub struct Evaluation<'a> {
    expected_receipt: &'a str,
    operator_feedback: &'a str,
}

impl Rollout {
    pub fn read(input: impl Read) -> Result<Self, Box<dyn Error>> {
        let rollout: Self = serde_json::from_reader(input).map_err(|error| {
            format!(
                "invalid Marble JSON at line {}, column {}",
                error.line(),
                error.column()
            )
        })?;
        if rollout.version != 1
            || rollout.workflow_id != "purchase-routing"
            || rollout.provenance != "synthetic"
        {
            return Err("expected a synthetic Marble purchase-routing v1 rollout".into());
        }
        if rollout.rollout_id.trim().is_empty() || rollout.events.is_empty() {
            return Err("expected a rollout ID and at least one event".into());
        }
        if !rollout.events.is_sorted_by_key(Event::time_ms) {
            return Err("event time must not decrease".into());
        }
        let Viewport { width, height } = rollout.viewport;
        if width == 0
            || height == 0
            || rollout.events.iter().any(
                |event| matches!(event, Event::Click { x, y, .. } if *x >= width || *y >= height),
            )
        {
            return Err("expected a nonempty viewport with clicks inside it".into());
        }
        Ok(rollout)
    }

    pub fn replay_through(&self, cutoff_ms: u64) -> Replay<'_> {
        let end = self
            .events
            .partition_point(|event| event.time_ms() <= cutoff_ms);
        Replay {
            source: Source {
                provider: "marble",
                workflow_id: &self.workflow_id,
                rollout_id: &self.rollout_id,
                provenance: &self.provenance,
            },
            events: &self.events[..end],
        }
    }

    pub fn evaluation(&self) -> Evaluation<'_> {
        Evaluation {
            expected_receipt: &self.expected_receipt,
            operator_feedback: &self.operator_feedback,
        }
    }
}
