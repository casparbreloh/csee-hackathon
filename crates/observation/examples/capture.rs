use carry_observation::capture::{CaptureOptions, MacosCapture};
use std::{
    io::{self, Write},
    time::Duration,
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut options = CaptureOptions::default();
    let mut max_events = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--request-permission" => options.request_permission = true,
            "--check-permission" => options.permission_check_only = true,
            "--purchase-selections" => options.purchase_selections = true,
            "--mail-numbers" => options.mail_numbers = true,
            "--duration-seconds" => {
                let seconds = args.next().ok_or("missing duration")?.parse::<f64>()?;
                options.duration = Some(Duration::try_from_secs_f64(seconds)?);
            }
            "--max-events" => {
                let count = args.next().ok_or("missing event count")?.parse::<usize>()?;
                if count == 0 {
                    return Err("event count must be positive".into());
                }
                max_events = Some(count);
            }
            "--help" | "-h" => {
                println!(
                    "capture [--check-permission] [--request-permission] [--duration-seconds N] [--max-events N] [--purchase-selections] [--mail-numbers]\nStreams normalized NDJSON to stdout. Ctrl-C stops capture. No permission prompt unless requested."
                );
                return Ok(());
            }
            _ => return Err(format!("unknown argument: {arg}").into()),
        }
    }
    let capture = MacosCapture::start(options)?;
    let mut stdout = io::stdout().lock();
    for event in capture.take(max_events.unwrap_or(usize::MAX)) {
        serde_json::to_writer(&mut stdout, &event?)?;
        stdout.write_all(b"\n")?;
        stdout.flush()?;
    }
    Ok(())
}
