use std::{
    error::Error,
    ffi::OsString,
    fs,
    io::{BufRead, Write},
    path::Path,
};

use serde::{Deserialize, Serialize};

use crate::{
    capture::Observation,
    decision_step::OpenAiDecisionProvider,
    event_workflow::{DecisionMode, Workflow, WorkflowEngine},
    request_profiles::RequestProfiles,
};

use super::{PurchaseTrigger, ReplayContext};

#[derive(Deserialize)]
struct RecordingHeader {
    #[serde(flatten)]
    context: ReplayContext,
    profiles: serde_json::Value,
}

pub fn run(
    args: impl IntoIterator<Item = OsString>,
    input: impl BufRead,
    output: impl Write,
) -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = args.into_iter().collect();
    match args.as_slice() {
        [] => replay_observations(PurchaseTrigger::default(), input, output),
        [flag, path] if flag == "--workflow" => {
            let path = Path::new(path);
            let workflow = load_workflow(path)?;
            let trigger = PurchaseTrigger::with_workflow(RequestProfiles::default(), workflow)
                .map_err(|error| invalid_workflow(path, error))?;
            replay_observations(trigger, input, output)
        }
        [mode, flag, path, options @ ..] if mode == "--signals" && flag == "--workflow" => {
            let workflow = load_workflow(Path::new(path))?;
            let decisions = decision_mode(options, &workflow)?;
            let engine = WorkflowEngine::new(workflow).with_decisions(decisions);
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(replay_signals(engine, input, output))
        }
        _ => Err(USAGE.into()),
    }
}

const USAGE: &str = "usage: purchase_trigger [--workflow <path.json> | --signals --workflow <path.json> [--decision-record <path.json> | --live-decisions]] < input.ndjson";

fn decision_mode(
    options: &[OsString],
    workflow: &Workflow,
) -> Result<DecisionMode, Box<dyn Error>> {
    match options {
        [] => Ok(DecisionMode::Disabled),
        [flag, path] if flag == "--decision-record" && workflow.has_decisions() => {
            let record = serde_json::from_reader(fs::File::open(path)?)?;
            Ok(DecisionMode::Recorded(record))
        }
        [flag] if flag == "--live-decisions" && workflow.has_decisions() => Ok(DecisionMode::Live(
            Box::new(OpenAiDecisionProvider::from_env()?),
        )),
        _ => Err(USAGE.into()),
    }
}

async fn replay_signals(
    mut engine: WorkflowEngine,
    input: impl BufRead,
    mut output: impl Write,
) -> Result<(), Box<dyn Error>> {
    for line in input.lines() {
        let frame = serde_json::from_str(&line?)?;
        if let Some(candidate) = engine.ingest(&frame).await? {
            write_decision(&mut output, &candidate)?;
        }
    }
    Ok(())
}

fn replay_observations(
    mut trigger: PurchaseTrigger,
    input: impl BufRead,
    output: impl Write,
) -> Result<(), Box<dyn Error>> {
    let mut has_context = false;
    replay(input, output, |index, line| {
        if index == 0
            && let Ok(RecordingHeader {
                context:
                    ReplayContext::PurchaseReplayContext {
                        schema_version,
                        state,
                    },
                profiles,
            }) = serde_json::from_str(line)
        {
            if schema_version != 1 {
                return Err("invalid purchase replay context".into());
            }
            trigger.restore(state, RequestProfiles::from_json(&profiles.to_string())?);
            has_context = true;
            return Ok(None);
        }
        let event: Observation = serde_json::from_str(line)?;
        if has_context && !trigger.engine.continues_with(&event) {
            return Err("observation does not continue the recorded capture".into());
        }
        Ok(trigger.ingest(&event))
    })
}

fn replay<O: Serialize>(
    input: impl BufRead,
    mut output: impl Write,
    mut ingest: impl FnMut(usize, &str) -> Result<Option<O>, Box<dyn Error>>,
) -> Result<(), Box<dyn Error>> {
    for (index, line) in input.lines().enumerate() {
        if let Some(decision) = ingest(index, &line?)? {
            write_decision(&mut output, &decision)?;
        }
    }
    Ok(())
}

fn write_decision(
    output: &mut impl Write,
    decision: &impl Serialize,
) -> Result<(), Box<dyn Error>> {
    serde_json::to_writer(&mut *output, decision)?;
    output.write_all(b"\n")?;
    output.flush()?;
    Ok(())
}

fn load_workflow(path: &Path) -> Result<Workflow, Box<dyn Error>> {
    let json = fs::read_to_string(path)
        .map_err(|error| format!("cannot read workflow file {}: {error}", path.display()))?;
    Workflow::from_json(&json).map_err(|error| invalid_workflow(path, error))
}

fn invalid_workflow(path: &Path, error: impl std::fmt::Display) -> Box<dyn Error> {
    format!("invalid workflow file {}: {error}", path.display()).into()
}
