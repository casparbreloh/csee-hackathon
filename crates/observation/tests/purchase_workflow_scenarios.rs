use carry_observation::purchase_trigger::replay;
use serde_json::{Value, json};
use std::{ffi::OsString, path::PathBuf};

const MATCH: &str = include_str!("fixtures/purchase/match.ndjson");
const MISMATCH: &str = include_str!("fixtures/purchase/mismatch.ndjson");
const WORKFLOW: &str = include_str!("../workflows/numbers-finder.json");

#[test]
fn a_runtime_workflow_replays_a_match_with_the_original_evidence() {
    let mut replay = WorkflowReplay::new();
    replay.run_default();
    replay.should_trigger_for_matching_request();

    replay.run();
    replay.should_trigger_for_matching_request();
}

#[test]
fn a_runtime_workflow_holds_for_a_different_request_id() {
    let mut replay = WorkflowReplay::new();
    replay.select_different_request();

    replay.run();
    replay.should_hold();
}

#[test]
fn a_runtime_workflow_holds_when_the_finder_baseline_is_unknown() {
    let mut replay = WorkflowReplay::new();
    replay.obscure_finder_baseline();

    replay.run();
    replay.should_hold();
}

#[test]
fn editing_only_the_workflow_window_expires_the_same_handoff() {
    let mut replay = WorkflowReplay::new();
    replay.run();
    replay.should_trigger_for_matching_request();

    replay.shorten_window_to_one_second();
    replay.run();
    replay.should_hold();
}

#[test]
fn reversed_signal_order_is_rejected_before_replay() {
    let mut replay = WorkflowReplay::new();
    replay.corrupt_first_observation();
    replay.reverse_signal_order();

    replay.should_reject_workflow("needs wait signals");
}

#[test]
fn a_workflow_without_id_equality_is_rejected() {
    let mut replay = WorkflowReplay::new();
    replay.remove_equality_requirement();

    replay.should_reject_workflow("match_item_id");
}

#[test]
fn a_zero_length_handoff_window_is_rejected() {
    let mut replay = WorkflowReplay::new();
    replay.zero_window();

    replay.should_reject_workflow("window_ms");
}

struct WorkflowReplay {
    _dir: tempfile::TempDir,
    workflow: PathBuf,
    input: String,
    output: Vec<u8>,
}

impl WorkflowReplay {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let workflow = dir.path().join("workflow.json");
        std::fs::write(&workflow, WORKFLOW).unwrap();
        Self {
            _dir: dir,
            workflow,
            input: MATCH
                .replace(r#""observed_at_ms":1500"#, r#""observed_at_ms":2500"#)
                .replace(r#""captured_at_ms":1501"#, r#""captured_at_ms":2501"#),
            output: Vec::new(),
        }
    }

    fn select_different_request(&mut self) {
        self.input = MISMATCH.into();
    }

    fn obscure_finder_baseline(&mut self) {
        self.input = self.input.replace(
            r#"{"state":"selected","value":"P-105.txt"}"#,
            r#"{"state":"unknown"}"#,
        );
    }

    fn corrupt_first_observation(&mut self) {
        self.input = "not NDJSON\n".into();
    }

    fn edit_workflow(&self, edit: impl FnOnce(&mut Value)) {
        let mut workflow: Value = serde_json::from_str(WORKFLOW).unwrap();
        edit(&mut workflow);
        std::fs::write(&self.workflow, workflow.to_string()).unwrap();
    }

    fn shorten_window_to_one_second(&self) {
        self.edit_workflow(|workflow| workflow["steps"][2]["window_ms"] = json!(1000));
    }

    fn reverse_signal_order(&self) {
        self.edit_workflow(|workflow| workflow["steps"].as_array_mut().unwrap().swap(0, 3));
    }

    fn remove_equality_requirement(&self) {
        self.edit_workflow(|workflow| {
            workflow["steps"].as_array_mut().unwrap().remove(4);
        });
    }

    fn zero_window(&self) {
        self.edit_workflow(|workflow| workflow["steps"][2]["window_ms"] = json!(0));
    }

    fn run_default(&mut self) {
        self.output.clear();
        replay::run([], self.input.as_bytes(), &mut self.output).unwrap();
    }

    fn args(&self) -> [OsString; 2] {
        ["--workflow".into(), self.workflow.clone().into_os_string()]
    }

    fn run(&mut self) {
        self.output.clear();
        replay::run(self.args(), self.input.as_bytes(), &mut self.output).unwrap();
    }

    #[track_caller]
    fn should_trigger_for_matching_request(&self) {
        let actual: Value = serde_json::from_slice(&self.output).unwrap();
        assert_eq!(
            actual,
            json!({
                "request_id": "P-104",
                "filename": "P-104.txt",
                "evidence_event_ids": ["purchase-match:3", "purchase-match:6"]
            })
        );
    }

    #[track_caller]
    fn should_hold(&self) {
        assert!(
            self.output.is_empty(),
            "unexpected decision: {}",
            String::from_utf8_lossy(&self.output)
        );
    }

    #[track_caller]
    fn should_reject_workflow(&mut self, field: &str) {
        self.output.clear();
        let error = replay::run(self.args(), self.input.as_bytes(), &mut self.output)
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("workflow.json") && error.contains(field),
            "{error}"
        );
        self.should_hold();
    }
}
