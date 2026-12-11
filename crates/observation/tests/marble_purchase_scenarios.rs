use std::{
    io::Write,
    process::{Command, Output, Stdio},
};

use serde_json::{Value, json};

const P104: &str = include_str!("fixtures/marble_purchase/P-104.json");

#[test]
fn replay_keeps_marble_source_and_original_event_order_and_time() {
    MarbleRollout::sample().replay_at(4100).should_equal(json!({
        "source": {
            "provider": "marble",
            "workflow_id": "purchase-routing",
            "rollout_id": "P-104",
            "provenance": "synthetic"
        },
        "events": [
            {"t_ms": 500, "node_id": "budget", "target": "Check budget", "type": "click", "x": 142, "y": 254},
            {"t_ms": 1400, "node_id": "vendor", "target": "Inspect vendors", "type": "click", "x": 372, "y": 254},
            {"t_ms": 2300, "node_id": "route", "target": "Operator confirms route", "type": "observe"},
            {"t_ms": 3200, "node_id": "route", "target": "Vendor review", "type": "click", "x": 372, "y": 454},
            {"t_ms": 4100, "node_id": "verify", "target": "Read receipt", "type": "observe"}
        ]
    }));
}

#[test]
fn prefix_excludes_later_events_and_evaluation_labels() {
    MarbleRollout::sample().replay_at(1400).should_equal(json!({
        "source": {
            "provider": "marble",
            "workflow_id": "purchase-routing",
            "rollout_id": "P-104",
            "provenance": "synthetic"
        },
        "events": [
            {"t_ms": 500, "node_id": "budget", "target": "Check budget", "type": "click", "x": 142, "y": 254},
            {"t_ms": 1400, "node_id": "vendor", "target": "Inspect vendors", "type": "click", "x": 372, "y": 254}
        ]
    }));
}

#[test]
fn evaluator_reads_labels_without_replay_events() {
    MarbleRollout::sample().evaluation().should_equal(json!({
        "expected_receipt": "P-104 → Vendor review",
        "operator_feedback": "An active alternative is not approval to switch vendors. Ask vendor review."
    }));
}

#[test]
fn reject_truncated_json_without_replay_output() {
    MarbleRollout::truncated()
        .replay_at(1400)
        .should_reject("invalid Marble JSON");
}

#[test]
fn reject_time_reversal_even_beyond_the_replay_cutoff() {
    MarbleRollout::out_of_order()
        .replay_at(1400)
        .should_reject("event time must not decrease");
}

#[test]
fn reject_a_click_with_missing_coordinates() {
    MarbleRollout::incomplete_click()
        .replay_at(1400)
        .should_reject("invalid Marble JSON");
}

struct MarbleRollout(String);

impl MarbleRollout {
    fn sample() -> Self {
        Self(P104.into())
    }

    fn truncated() -> Self {
        Self(P104.trim_end().strip_suffix('}').unwrap().into())
    }

    fn out_of_order() -> Self {
        Self::changed(|sample| sample["events"][4]["t_ms"] = json!(3100))
    }

    fn incomplete_click() -> Self {
        Self::changed(|sample| {
            sample["events"][0].as_object_mut().unwrap().remove("x");
        })
    }

    fn changed(change: impl FnOnce(&mut Value)) -> Self {
        let mut sample = serde_json::from_str(P104).unwrap();
        change(&mut sample);
        Self(sample.to_string())
    }

    fn replay_at(&self, ms: u64) -> ImportResult {
        self.run(&["replay", &ms.to_string()])
    }

    fn evaluation(&self) -> ImportResult {
        self.run(&["evaluation"])
    }

    fn run(&self, args: &[&str]) -> ImportResult {
        let mut importer = Command::new(env!("CARGO_BIN_EXE_import-marble-purchase"))
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        importer
            .stdin
            .take()
            .unwrap()
            .write_all(self.0.as_bytes())
            .unwrap();
        ImportResult(importer.wait_with_output().unwrap())
    }
}

struct ImportResult(Output);

impl ImportResult {
    #[track_caller]
    fn should_equal(self, expected: Value) {
        assert!(self.0.status.success(), "{:?}", self.0);
        assert_eq!(
            serde_json::from_slice::<Value>(&self.0.stdout).unwrap(),
            expected
        );
    }

    #[track_caller]
    fn should_reject(self, reason: &str) {
        assert!(!self.0.status.success(), "{:?}", self.0);
        assert!(self.0.stdout.is_empty(), "{:?}", self.0);
        assert!(
            String::from_utf8_lossy(&self.0.stderr).contains(reason),
            "{:?}",
            self.0
        );
    }
}
