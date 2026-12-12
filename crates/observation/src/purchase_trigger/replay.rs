use std::{
    error::Error,
    ffi::OsString,
    fs,
    io::{BufRead, Write},
    path::Path,
};

use serde::{Serialize, de::DeserializeOwned};

use crate::{
    event_workflow::{Workflow, WorkflowEngine},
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
        [mode, flag, path] if mode == "--signals" && flag == "--workflow" => {
            let mut engine = WorkflowEngine::new(load_workflow(Path::new(path))?);
            replay(input, output, |frame| Ok(engine.ingest(frame)?))
        }
        _ => Err(
            "usage: purchase_trigger [[--signals] --workflow <path.json>] < input.ndjson".into(),
        ),
    }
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
            serde_json::to_writer(&mut output, &decision)?;
            output.write_all(b"\n")?;
            output.flush()?;
        }
    }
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
