use std::{collections::HashSet, io, num::NonZeroU64};

use serde::Deserialize;

use super::SignalValue;

#[derive(Debug)]
pub struct Workflow {
    pub(super) id: String,
    pub(super) version: u32,
    pub(super) bind_signal: String,
    pub(super) window_ms: NonZeroU64,
    pub(super) gates: Vec<Gate>,
    pub(super) match_signal: String,
}

#[derive(Debug)]
pub(super) struct Gate {
    pub signal: String,
    pub equals: SignalValue,
    pub on_match: Path,
    pub otherwise: Path,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(super) enum Path {
    Continue,
    Hold,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WorkflowFile {
    schema_version: u32,
    workflow_id: String,
    workflow_version: u32,
    steps: Vec<Step>,
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum Step {
    Wait {
        signal: String,
    },
    BindItemId,
    Expire {
        window_ms: u64,
    },
    Branch {
        equals: SignalValue,
        on_match: Path,
        otherwise: Path,
    },
    MatchItemId,
    Emit,
}

impl Workflow {
    pub fn from_json(json: &str) -> io::Result<Self> {
        use Step::*;

        let file: WorkflowFile = serde_json::from_str(json).map_err(invalid)?;
        if file.schema_version != 1 {
            return Err(invalid("unsupported workflow schema_version"));
        }
        if file.workflow_id.trim().is_empty() || file.workflow_version == 0 {
            return Err(invalid(
                "workflow_id and a positive workflow_version are required",
            ));
        }
        let [
            Wait {
                signal: bind_signal,
            },
            BindItemId,
            Expire { window_ms },
            middle @ ..,
            Wait {
                signal: match_signal,
            },
            MatchItemId,
            Emit,
        ] = file.steps.as_slice()
        else {
            return Err(invalid(
                "steps must be wait, bind_item_id, expire, optional wait/branch pairs, wait, match_item_id, emit",
            ));
        };
        let window_ms =
            NonZeroU64::new(*window_ms).ok_or_else(|| invalid("window_ms must be positive"))?;
        let mut names = HashSet::new();
        for step in &file.steps {
            if let Wait { signal } = step
                && (signal.trim().is_empty() || !names.insert(signal))
            {
                return Err(invalid("wait signal names must be nonempty and distinct"));
            }
        }
        let mut gates = Vec::new();
        for pair in middle.chunks(2) {
            let [
                Wait { signal },
                Branch {
                    equals,
                    on_match,
                    otherwise,
                },
            ] = pair
            else {
                return Err(invalid(
                    "each intermediate wait must be followed by a branch",
                ));
            };
            if *equals == SignalValue::Unknown(()) {
                return Err(invalid("branch cannot compare against null"));
            }
            gates.push(Gate {
                signal: signal.clone(),
                equals: equals.clone(),
                on_match: *on_match,
                otherwise: *otherwise,
            });
        }
        Ok(Self {
            id: file.workflow_id,
            version: file.workflow_version,
            bind_signal: bind_signal.clone(),
            window_ms,
            gates,
            match_signal: match_signal.clone(),
        })
    }

    pub(crate) fn require_signals(&self, bind: &str, matching: &str) -> io::Result<()> {
        if self.bind_signal != bind || self.match_signal != matching || !self.gates.is_empty() {
            return Err(invalid(format!(
                "this observation adapter needs wait signals {bind} then {matching}, without branches; use --signals for named signal frames"
            )));
        }
        Ok(())
    }
}

fn invalid(error: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error)
}
