mod infra;

use std::{env, error::Error, io, io::Write, process::ExitCode};

use infra::Rollout;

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
    let args: Vec<_> = env::args().skip(1).collect();
    let cutoff =
        match args.as_slice() {
            [mode, cutoff] if mode == "replay" => Some(cutoff.parse::<u64>()?),
            [mode] if mode == "evaluation" => None,
            _ => return Err(
                "usage: import-marble-purchase (replay <through-ms> | evaluation) < rollout.json"
                    .into(),
            ),
        };

    let rollout = Rollout::read(io::stdin().lock())?;
    let mut output = io::stdout().lock();
    match cutoff {
        Some(ms) => serde_json::to_writer(&mut output, &rollout.replay_through(ms))?,
        None => serde_json::to_writer(&mut output, &rollout.evaluation())?,
    }
    writeln!(output)?;
    Ok(())
}
