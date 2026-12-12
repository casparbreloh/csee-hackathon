use std::{
    error::Error,
    ffi::OsString,
    fs,
    io::{BufRead, Write},
    path::Path,
};

use serde::{Serialize, de::DeserializeOwned};

use crate::{
    decision_step::OpenAiDecisionProvider,
    event_workflow::{DecisionMode, Workflow, WorkflowEngine},
    request_profiles::RequestProfiles,
};

use super::PurchaseTrigger;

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
    replay(input, output, |event| Ok(trigger.ingest(event)))
}

fn replay<I: DeserializeOwned, O: Serialize>(
    input: impl BufRead,
    mut output: impl Write,
    mut ingest: impl FnMut(&I) -> Result<Option<O>, Box<dyn Error>>,
) -> Result<(), Box<dyn Error>> {
    for line in input.lines() {
        let event = serde_json::from_str(&line?)?;
        if let Some(decision) = ingest(&event)? {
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
