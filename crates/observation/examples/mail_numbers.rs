use carry_observation::mail_numbers::MailNumbersCorrelator;
use std::io::{self, Write};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut correlator = MailNumbersCorrelator::default();
    let mut stdout = io::stdout().lock();
    for line in io::stdin().lines() {
        let event = serde_json::from_str(&line?)?;
        if let Some(correlation) = correlator.ingest(&event) {
            serde_json::to_writer(&mut stdout, &correlation)?;
            stdout.write_all(b"\n")?;
            stdout.flush()?;
        }
    }
    Ok(())
}
