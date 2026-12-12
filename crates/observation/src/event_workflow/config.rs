use std::{
    collections::{BTreeMap, HashSet},
    io,
    num::NonZeroU64,
};

use serde::Deserialize;

use crate::decision_step::DecisionStep;

use super::SignalValue;

#[derive(Debug)]
pub struct Workflow {
    pub(crate) id: String,
    pub(crate) version: u32,
    pub(super) bind_signal: String,
    pub(super) window_ms: NonZeroU64,
    pub(super) interleaved: bool,
    pub(crate) resume_on_app_switch: bool,
    pub(super) gates: Vec<Gate>,
    pub(super) match_signal: String,
    pub(crate) labels: WorkflowLabels,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct WorkflowLabels {
    pub(crate) title: Option<String>,
    pub(crate) waiting: BTreeMap<String, String>,
    pub(crate) checking: BTreeMap<String, String>,
    pub(crate) branches: BTreeMap<String, String>,
}

#[derive(Debug)]
pub(super) struct Gate {
    pub signal: String,
    pub check: GateCheck,
}

#[derive(Debug)]
pub(super) enum GateCheck {
    Branch {
        equals: SignalValue,
        on_match: Path,
        otherwise: Path,
    },
    Decide {
        decision: DecisionStep,
        paths: BTreeMap<String, Path>,
    },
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
    #[serde(default)]
    interleaved: bool,
    #[serde(default)]
    resume_on_app_switch: bool,
    #[serde(default)]
    labels: WorkflowLabels,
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
    Decide {
        decision: DecisionStep,
        #[serde(deserialize_with = "carry_model::json::unique_fields")]
        paths: BTreeMap<String, Path>,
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
                "steps must be wait, bind_item_id, expire, optional wait/branch or wait/decide pairs, wait, match_item_id, emit",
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
        let gate_step_count = middle.len();
        if file.interleaved && gate_step_count != 0 {
            return Err(invalid(
                "interleaved workflows cannot have intermediate gates",
            ));
        }
        let bind_signal = bind_signal.clone();
        let match_signal = match_signal.clone();
        let mut middle = file.steps.into_iter().skip(3).take(gate_step_count);
        let mut gates = Vec::new();
        while let Some(step) = middle.next() {
            let Wait { signal } = step else {
                return Err(invalid("each intermediate gate must start with wait"));
            };
            let check = match middle.next() {
                Some(Branch {
                    equals,
                    on_match,
                    otherwise,
                }) => GateCheck::Branch {
                    equals,
                    on_match,
                    otherwise,
                },
                Some(Decide { decision, paths }) => {
                    if decision.branches().len() != paths.len()
                        || !decision
                            .branches()
                            .iter()
                            .all(|branch| paths.contains_key(branch))
                    {
                        return Err(invalid(
                            "decision paths must map every declared branch and no others",
                        ));
                    }
                    if !decision.requires(&signal) {
                        return Err(invalid("decision must require its wait signal"));
                    }
                    GateCheck::Decide { decision, paths }
                }
                _ => {
                    return Err(invalid(
                        "each intermediate wait must be followed by branch or decide",
                    ));
                }
            };
            gates.push(Gate { signal, check });
        }
        Ok(Self {
            id: file.workflow_id,
            version: file.workflow_version,
            bind_signal,
            window_ms,
            interleaved: file.interleaved,
            resume_on_app_switch: file.resume_on_app_switch,
            gates,
            match_signal,
            labels: file.labels,
        })
    }

    pub fn has_decisions(&self) -> bool {
        self.gates
            .iter()
            .any(|gate| matches!(gate.check, GateCheck::Decide { .. }))
    }

    pub(crate) fn wait_signals(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.bind_signal.as_str())
            .chain(self.gates.iter().map(|gate| gate.signal.as_str()))
            .chain(std::iter::once(self.match_signal.as_str()))
    }

    pub(crate) fn require_signals(&self, bind: &str, matching: &str) -> io::Result<()> {
        if self.bind_signal != bind
            || self.match_signal != matching
            || !self.gates.is_empty()
            || self.interleaved
            || self.resume_on_app_switch
        {
            return Err(invalid(format!(
                "this observation adapter needs wait signals {bind} then {matching}, without gates, interleaving, or app-switch resume; use --signals for named signal frames"
            )));
        }
        Ok(())
    }
}

fn invalid(error: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error)
}
