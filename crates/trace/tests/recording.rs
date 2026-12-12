use carry_trace::{
    Cause, Collector, Fact, Gap,
    recording::{Recorder, Recording},
};
use std::{
    fs,
    io::{BufReader, Cursor},
};

fn match_workflow(collector: &Collector, cursor: u64) {
    collector
        .producer()
        .attempt(Cause {
            session_id: "fictional-session".into(),
            cursor,
            observation_id: format!("observation-{cursor}"),
            evidence_event_ids: ["previous".into(), format!("observation-{cursor}")],
        })
        .emit(
            carry_trace::Emitter::Observation,
            Fact::Matched {
                workflow: "example-workflow".into(),
            },
            None,
        );
}

#[test]
fn a_slow_subscriber_gets_a_gap_without_changing_other_subscribers() {
    let collector = Collector::new(2);
    let mut current = collector.subscribe();
    let mut slow = collector.subscribe();
    for cursor in 1..=4 {
        match_workflow(&collector, cursor);
        assert_eq!(current.read()[0].sequence, cursor);
    }
    let backlog = slow.read();
    assert_eq!(
        backlog[0].fact,
        Fact::Gap {
            missed: 2,
            reason: Gap::Retention
        }
    );
    assert_eq!(
        backlog
            .iter()
            .map(|event| event.sequence)
            .collect::<Vec<_>>(),
        [2, 3, 4]
    );
    assert!(slow.read().is_empty());
}

#[test]
fn one_recording_round_trips_the_live_stream() {
    let collector = Collector::new(4);
    let mut live = collector.subscribe();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("carry.ndjson");
    let recorder = Recorder::start(&path, collector.subscribe()).unwrap();
    assert!(Recorder::start(&path, collector.subscribe()).is_err());
    match_workflow(&collector, 1);
    let events = live.read();
    recorder.finish().unwrap();

    let recording = Recording::read(BufReader::new(fs::File::open(&path).unwrap())).unwrap();
    assert_eq!(recording.events, events);
    assert_eq!(
        serde_json::to_value(&events[0]).unwrap()["emitter"],
        "observation"
    );
    assert!(recording.complete);
    assert!(recording.is_lossless());
}

#[test]
fn version_two_round_trips_watch_facts_without_attempts() {
    use carry_trace::{Emitter, Input, Source, Watch};

    let collector = Collector::new(4);
    let mut live = collector.subscribe();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("watch.ndjson");
    let producer = collector.producer();
    producer.watch(
        Emitter::Agent,
        Watch {
            key: "learned:1".into(),
            title: "Repeated file move".into(),
            source: Source::Learned,
            status: "pending".into(),
            inputs: vec![Input {
                title: "New item presence".into(),
                observation_id: None,
                seen: false,
            }],
            next: "Wait for a new item in this context".into(),
        },
    );
    producer.clear_watch(Emitter::Agent, "learned:1".into());
    let events = live.read();
    Recorder::start(&path, collector.subscribe())
        .unwrap()
        .finish()
        .unwrap();

    let recording = Recording::read(BufReader::new(fs::File::open(&path).unwrap())).unwrap();
    assert!(matches!(
        recording.header,
        carry_trace::recording::Record::Header { version: 2, .. }
    ));
    assert!(recording.is_lossless());
    assert_eq!(recording.events, events);
    assert!(
        events
            .iter()
            .all(|event| event.attempt_id.is_none() && event.cause.is_none())
    );
}

#[test]
fn replay_inputs_are_kept_out_of_the_default_trace() {
    use carry_trace::replay_inputs::InputRecorder;
    use serde_json::{Value, json};

    let collector = Collector::new(4);
    let dir = tempfile::tempdir().unwrap();
    let trace = dir.path().join("carry.ndjson");
    let inputs = dir.path().join("inputs.ndjson");
    let recorder = Recorder::start(&trace, collector.subscribe()).unwrap();
    let (writer, capture) =
        InputRecorder::start(&inputs, collector.subscribe().run_id(), 4).unwrap();
    match_workflow(&collector, 1);
    capture.record(json!({"table": [["Fictional raw cell"]]}));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    while !fs::read_to_string(&inputs)
        .unwrap()
        .contains("Fictional raw cell")
    {
        assert!(
            std::time::Instant::now() < deadline,
            "input must be visible before Quit"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    writer.finish().unwrap();
    recorder.finish().unwrap();

    let trace_text = fs::read_to_string(trace).unwrap();
    let input_text = fs::read_to_string(inputs).unwrap();
    assert!(!trace_text.contains("Fictional raw cell"));
    let records = input_text
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(records[0]["run_id"], collector.subscribe().run_id());
    assert_eq!(records[1]["input"]["table"][0][0], "Fictional raw cell");
    assert_eq!(records[2], json!({"record": "complete", "missed": 0}));
}

#[test]
fn missing_tail_and_known_gaps_are_not_clean_recordings() {
    let collector = Collector::new(1);
    match_workflow(&collector, 1);
    match_workflow(&collector, 2);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("carry.ndjson");
    Recorder::start(&path, collector.subscribe())
        .unwrap()
        .finish()
        .unwrap();
    let text = fs::read_to_string(path).unwrap();
    let complete = Recording::read(Cursor::new(&text)).unwrap();
    assert!(complete.complete);
    assert!(!complete.is_lossless());

    let prefix = text
        .rsplit_once('\n')
        .unwrap()
        .0
        .rsplit_once('\n')
        .unwrap()
        .0;
    let mut torn = format!("{prefix}\n{{\"record\":\"").into_bytes();
    torn.extend_from_slice(&"Ü".as_bytes()[..1]);
    let interrupted = Recording::read(Cursor::new(torn)).unwrap();
    assert_eq!(interrupted.events, complete.events);
    assert!(!interrupted.complete);
    assert!(!interrupted.is_lossless());
}
