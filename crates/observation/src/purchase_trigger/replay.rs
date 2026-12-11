use std::{
    error::Error,
    ffi::OsString,
    fs,
    io::{BufRead, Write},
    num::NonZeroU64,
    path::Path,
};

use serde::Deserialize;

use super::{HandoffWindow, PurchaseTrigger};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WorkflowFile {
    signal_order: Vec<String>,
    request_id_comparison: String,
    window_ms: u64,
}

impl WorkflowFile {
    fn parse(json: &str) -> Result<HandoffWindow, Box<dyn Error>> {
        let workflow: Self = serde_json::from_str(json)?;
        if workflow.signal_order != ["numbers_request", "finder_selection"] {
            return Err(r#"signal_order must be ["numbers_request", "finder_selection"]"#.into());
        }
        if workflow.request_id_comparison != "equal" {
            return Err(r#"request_id_comparison must be "equal""#.into());
        }
        let window = NonZeroU64::new(workflow.window_ms).ok_or("window_ms must be positive")?;
        Ok(HandoffWindow(window))
    }
}

fn trigger_for(
    args: impl IntoIterator<Item = OsString>,
) -> Result<PurchaseTrigger, Box<dyn Error>> {
    let mut args = args.into_iter();
    match (args.next(), args.next(), args.next()) {
        (None, None, None) => Ok(PurchaseTrigger::default()),
        (Some(flag), Some(path), None) if flag == "--workflow" => {
            let path = Path::new(&path);
            let json = fs::read_to_string(path).map_err(|error| {
                format!("cannot read workflow file {}: {error}", path.display())
            })?;
            let handoff_window = WorkflowFile::parse(&json)
                .map_err(|error| format!("invalid workflow file {}: {error}", path.display()))?;
            Ok(PurchaseTrigger {
                handoff_window,
                ..PurchaseTrigger::default()
            })
        }
        _ => Err("usage: purchase_trigger [--workflow <path.json>] < observations.ndjson".into()),
    }
}

pub fn run(
    args: impl IntoIterator<Item = OsString>,
    input: impl BufRead,
    mut output: impl Write,
) -> Result<(), Box<dyn Error>> {
    let mut trigger = trigger_for(args)?;
    for line in input.lines() {
        let event = serde_json::from_str(&line?)?;
        if let Some(decision) = trigger.ingest(&event) {
            serde_json::to_writer(&mut output, &decision)?;
            output.write_all(b"\n")?;
            output.flush()?;
        }
    }
    Ok(())
}
