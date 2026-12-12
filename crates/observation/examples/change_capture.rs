use std::{
    error::Error,
    fs,
    io::BufReader,
    process::ExitCode,
    time::{Duration, Instant},
};

use carry_observation::{
    changes::ChangeConfig,
    live_source::{LiveSource, SourceStatus, WatchConfig},
    request_profiles::RequestProfiles,
};

const USAGE: &str = "usage: change_capture [--root PATH | --no-root] [--deny BUNDLE_ID ...] [--request-permission] [--seconds N] [--observations PATH | --changes PATH]";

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
    let mut changes = ChangeConfig::new();
    let mut request_permission = false;
    let mut seconds = None;
    let mut replay = None;
    while let Some(arg) = args.next() {
        let mut value = || args.next().ok_or(USAGE);
        match arg.as_str() {
            "--root" => changes = changes.with_file_root(value()?),
            "--no-root" => changes = changes.without_file_root(),
            "--deny" => changes = changes.deny(value()?),
            "--request-permission" => request_permission = true,
            "--seconds" => seconds = Some(Duration::from_secs(value()?.parse()?)),
            "--observations" | "--changes" => replay = Some((arg.clone(), value()?)),
            _ => return Err(USAGE.into()),
        }
    }
    let config = WatchConfig::new(RequestProfiles::default()).with_changes(changes);
    let mut source = match replay {
        None => LiveSource::capture(config, request_permission)?,
        Some((mode, path)) => {
            let input = BufReader::new(fs::File::open(path)?);
            if mode == "--changes" {
                LiveSource::replay_changes(config, input, Duration::ZERO)
            } else {
                LiveSource::replay_observations(config, input, Duration::ZERO)
            }
        }
    };
    eprintln!("change_capture: watching");
    let started = Instant::now();
    loop {
        if let Some(change) = source.recv_change_timeout(Duration::from_millis(100)) {
            println!("{}", serde_json::to_string(&change)?);
        }
        match source.status() {
            SourceStatus::Running | SourceStatus::Paused => {}
            SourceStatus::Failed(reason) => return Err(reason.into()),
            SourceStatus::Finished | SourceStatus::Stopped => {
                while let Some(change) = source.try_recv_change() {
                    println!("{}", serde_json::to_string(&change)?);
                }
                return Ok(());
            }
        }
        if seconds.is_some_and(|limit| started.elapsed() >= limit) {
            source.stop();
            return Ok(());
        }
    }
}
