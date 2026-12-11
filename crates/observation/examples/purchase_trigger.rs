use carry_observation::purchase_trigger::PurchaseTrigger;
use std::io::{self, Write};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut trigger = PurchaseTrigger::default();
    let mut stdout = io::stdout().lock();
    for line in io::stdin().lines() {
        let event = serde_json::from_str(&line?)?;
        if let Some(decision) = trigger.ingest(&event) {
            serde_json::to_writer(&mut stdout, &decision)?;
            stdout.write_all(b"\n")?;
            stdout.flush()?;
        }
    }
    Ok(())
}
