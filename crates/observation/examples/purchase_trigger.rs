use carry_observation::purchase_trigger::replay;
use std::{env, io, process::ExitCode};

fn main() -> ExitCode {
    if let Err(error) = replay::run(
        env::args_os().skip(1),
        io::stdin().lock(),
        io::stdout().lock(),
    ) {
        eprintln!("{error}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
