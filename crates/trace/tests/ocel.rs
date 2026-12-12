use carry_trace::{Cause, Collector, Fact, Presentation, recording::Recorder};
use serde_json::Value;
use std::process::Command;

#[test]
fn ocel_keeps_interleaved_attempts_and_observation_links() {
    let collector = Collector::new(8);
    let first = collector.producer().attempt(Cause {
        session_id: "session".into(),
        cursor: 2,
        observation_id: "finder-match".into(),
        evidence_event_ids: ["numbers-selection".into(), "finder-match".into()],
    });
    let other = collector.producer().attempt(Cause {
        session_id: "session".into(),
        cursor: 3,
        observation_id: "unrelated".into(),
        evidence_event_ids: ["previous".into(), "unrelated".into()],
    });
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("recording.ndjson");
    let recorder = Recorder::start(&file, collector.subscribe()).unwrap();
    first.emit(
        carry_trace::Emitter::Observation,
        Fact::Matched {
            workflow: "numbers-to-finder".into(),
        },
        None,
    );
    other.emit(
        carry_trace::Emitter::Observation,
        Fact::Matched {
            workflow: "other-workflow".into(),
        },
        None,
    );
    first.emit(
        carry_trace::Emitter::Desktop,
        Fact::Presentation {
            action: Presentation::Shown,
        },
        Some("local-trace"),
    );
    recorder.finish().unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_carry-trace-ocel"))
        .arg(file)
        .output()
        .unwrap();
    assert!(output.status.success());
    let log: Value = serde_json::from_slice(&output.stdout).unwrap();
    let events = log["events"].as_array().unwrap();
    assert_eq!(
        events
            .iter()
            .map(|event| event["type"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["matched", "matched", "presentation_shown"]
    );
    let attempt = |index: usize| {
        events[index]["relationships"]
            .as_array()
            .unwrap()
            .iter()
            .find(|relation| relation["qualifier"] == "attempt")
            .unwrap()["objectId"]
            .as_str()
            .unwrap()
    };
    assert_eq!(attempt(0), attempt(2));
    assert_ne!(attempt(0), attempt(1));
    assert!(
        events[2]["relationships"]
            .as_array()
            .unwrap()
            .iter()
            .any(|relation| relation["objectId"]
                .as_str()
                .unwrap()
                .contains("finder-match"))
    );
}
