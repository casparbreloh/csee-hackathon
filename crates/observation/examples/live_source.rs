use std::{
    collections::HashMap,
    error::Error,
    fs,
    io::BufReader,
    path::PathBuf,
    process::ExitCode,
    time::{Duration, Instant},
};

use carry_observation::{
    event_workflow::Workflow,
    live_source::{LiveSource, SourceStatus, Trigger, WatchConfig},
    request_profiles::RequestProfiles,
};

const USAGE: &str = "usage: live_source --workflow PATH [--workflow PATH ...] [--profiles PATH] [--request-permission] [--seconds N] [--observations PATH | --signals PATH]";

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args().skip(1);
    let mut workflows = Vec::new();
    let mut profiles = RequestProfiles::default();
    let mut request_permission = false;
    let mut seconds = None;
    let mut replay = None;
    while let Some(arg) = args.next() {
        let mut value = || args.next().ok_or(USAGE);
        match arg.as_str() {
            "--workflow" => workflows.push(Workflow::from_json(&fs::read_to_string(value()?)?)?),
            "--profiles" => profiles = RequestProfiles::load(&PathBuf::from(value()?))?,
            "--request-permission" => request_permission = true,
            "--seconds" => seconds = Some(Duration::from_secs(value()?.parse()?)),
            "--observations" | "--signals" => replay = Some((arg.clone(), value()?)),
            _ => return Err(USAGE.into()),
        }
    }
    if workflows.is_empty() {
        return Err(USAGE.into());
    }
    let config = workflows
        .into_iter()
        .fold(WatchConfig::new(profiles), WatchConfig::with_workflow);
    let mut source = match replay {
        None => LiveSource::capture(config, request_permission)?,
        Some((mode, path)) => {
            let input = BufReader::new(fs::File::open(path)?);
            if mode == "--signals" {
                LiveSource::replay_signals(config, input, Duration::ZERO)
            } else {
                LiveSource::replay_observations(config, input, Duration::ZERO)
            }
        }
    };
    eprintln!("live_source: watching");
    let started = Instant::now();
    let mut seen = HashMap::new();
    loop {
        if let Some(trigger) = source.recv_timeout(Duration::from_millis(100)) {
            print_trigger(&trigger)?;
        }
        for progress in source.progress() {
            if seen.insert(progress.rule.clone(), progress.sequence) != Some(progress.sequence)
                && let Some(step) = progress.steps.last()
            {
                eprintln!(
                    "progress {} {:?} {}: {}",
                    progress.rule, progress.state, step.diagnostic, step.label
                );
            }
        }
        match source.status() {
            SourceStatus::Running | SourceStatus::Paused => {}
            SourceStatus::Failed(reason) => return Err(reason.into()),
            SourceStatus::Finished | SourceStatus::Stopped => {
                while let Some(trigger) = source.try_recv() {
                    print_trigger(&trigger)?;
                }
                return Ok(());
            }
        }
        if seconds.is_some_and(|limit| started.elapsed() >= limit) {
            source.stop();
            eprintln!("live_source: stopped");
            return Ok(());
        }
    }
}

fn print_trigger(trigger: &Trigger) -> Result<(), Box<dyn Error>> {
    let facts: Vec<_> = trigger
        .facts
        .iter()
        .map(|fact| serde_json::json!({"name": fact.name, "observation_id": fact.observation_id}))
        .collect();
    println!(
        "{}",
        serde_json::json!({
            "candidate": trigger.candidate,
            "session_id": trigger.session_id,
            "cursor": trigger.cursor,
            "facts": facts,
        })
    );
    Ok(())
}
