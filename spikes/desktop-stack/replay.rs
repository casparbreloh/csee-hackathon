use serde::Deserialize;
use std::{env, error::Error, fs, time::Instant};

#[derive(Deserialize, PartialEq)]
struct Target {
    window: String,
    item: String,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum Event {
    Ready {
        #[serde(flatten)]
        target: Target,
    },
    Accept,
    FocusChanged,
    Execute {
        #[serde(flatten)]
        target: Target,
    },
}

#[derive(Deserialize)]
struct Scenario {
    name: String,
    events: Vec<Event>,
    expected: Vec<String>,
}

fn replay(events: &[Event]) -> Vec<&'static str> {
    let mut offer = None;
    let mut approval = None;

    events
        .iter()
        .map(|event| match event {
            Event::Ready { target } => {
                offer = Some(target);
                approval = None;
                "offer"
            }
            Event::Accept => {
                approval = offer.take();
                if approval.is_some() {
                    "approved"
                } else {
                    "blocked"
                }
            }
            Event::FocusChanged => {
                offer = None;
                approval = None;
                "silent"
            }
            Event::Execute { target } => {
                offer = None;
                if approval.take() == Some(target) {
                    "execute"
                } else {
                    "blocked"
                }
            }
        })
        .collect()
}

fn main() -> Result<(), Box<dyn Error>> {
    let fixture = env::args_os().nth(1).ok_or("Usage: replay <cases.json>")?;
    let scenarios: Vec<Scenario> = serde_json::from_slice(&fs::read(fixture)?)?;
    for scenario in &scenarios {
        assert_eq!(
            replay(&scenario.events),
            scenario.expected,
            "{}",
            scenario.name
        );
    }

    let iterations = 5_000;
    let batches = 25;
    let mut execution_count = 0;
    let mut samples = Vec::with_capacity(batches);
    for batch in 0..=batches {
        let start = Instant::now();
        for _ in 0..iterations {
            for scenario in &scenarios {
                execution_count += replay(&scenario.events)
                    .iter()
                    .filter(|&&decision| decision == "execute")
                    .count();
            }
        }
        if batch > 0 {
            samples.push(start.elapsed().as_secs_f64() * 1_000_000.0 / f64::from(iterations));
        }
    }
    samples.sort_by(f64::total_cmp);
    println!(
        "Rust: {} cases passed ({execution_count} execution decisions including warmup)",
        scenarios.len()
    );
    println!(
        "Time per full fixture replay: p50 {:.2} µs, p95 {:.2} µs",
        samples[12], samples[23]
    );
    Ok(())
}
