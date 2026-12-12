use carry_observation::purchase_trigger::replay;
use serde_json::{Value, json};

const STAGED: &str = include_str!("../workflows/staged-archive.json");
const MAIL_NUMBERS: &str = include_str!("../workflows/mail-numbers.json");
const NUMBERS_FINDER: &str = include_str!("../workflows/numbers-finder.json");
const HANDOFFS: &str = include_str!("fixtures/workflows/handoffs.ndjson");
const REMINDERS_ARCHIVE: &str = include_str!("fixtures/workflows/staged-archive.ndjson");

#[test]
fn signals_from_the_same_observation_can_bind_and_branch_in_workflow_order() {
    let replay = SignalReplay::from_trace(STAGED, REMINDERS_ARCHIVE);

    replay.should_emit(
        "staged-archive",
        ["reminders-demo:1", "selected-archive"],
        31100,
    );
}

#[test]
fn the_same_ordered_trace_can_run_either_handoff() {
    let mail = SignalReplay::from_trace(MAIL_NUMBERS, HANDOFFS);
    let finder = SignalReplay::from_trace(NUMBERS_FINDER, HANDOFFS);

    mail.should_emit(
        "mail-to-numbers",
        ["selected-mail", "selected-numbers"],
        30100,
    );
    finder.should_emit(
        "numbers-to-finder",
        ["selected-numbers", "selected-finder"],
        30600,
    );
}

#[test]
fn an_unsupported_event_does_not_make_previous_evidence_replayable() {
    let mut replay = SignalReplay::from_trace(STAGED, REMINDERS_ARCHIVE);
    replay.replay_after_unsupported_event();

    replay.should_emit(
        "staged-archive",
        ["reminders-demo:1", "selected-archive"],
        31100,
    );
}

#[test]
fn bind_and_match_require_distinct_observations() {
    let mut replay = SignalReplay::from_trace(MAIL_NUMBERS, HANDOFFS);
    replay.move_numbers_evidence_into_mail_observation();

    replay.should_hold();
}

#[test]
fn a_config_only_workflow_emits_a_candidate_with_original_evidence() {
    let mut replay = SignalReplay::new(STAGED);
    replay.select_reminder();
    replay.mark_ready(json!(true));
    replay.select_archive_item();

    replay.should_emit(
        "staged-archive",
        ["selected-reminder", "selected-archive"],
        30600,
    );
}

#[test]
fn a_branch_holds_on_unknown_and_uses_the_configured_comparison() {
    let mut replay = SignalReplay::new(STAGED);
    replay.select_reminder();
    replay.mark_ready(Value::Null);
    replay.select_archive_item();
    replay.should_hold();

    let mut replay = SignalReplay::new(STAGED);
    replay.select_reminder();
    replay.mark_ready(json!(false));
    replay.select_archive_item();
    replay.should_hold();

    replay.edit_workflow(|workflow| workflow["steps"][4]["equals"] = json!(false));
    replay.should_emit(
        "staged-archive",
        ["selected-reminder", "selected-archive"],
        30600,
    );
}

#[test]
fn a_gap_discards_pending_evidence() {
    let mut replay = SignalReplay::new(STAGED);
    replay.select_reminder();
    replay.skip_observation();
    replay.mark_ready(json!(true));
    replay.select_archive_item();

    replay.should_hold();
}

#[test]
fn repeated_and_out_of_order_frames_cannot_emit_again() {
    let mut replay = SignalReplay::new(STAGED);
    replay.select_reminder();
    replay.mark_ready(json!(true));
    replay.select_archive_item();
    replay.repeat_input();

    replay.should_emit(
        "staged-archive",
        ["selected-reminder", "selected-archive"],
        30600,
    );
}

#[test]
fn unsupported_steps_are_rejected_before_reading_input() {
    let mut replay = SignalReplay::new(STAGED);
    replay.edit_workflow(|workflow| workflow["steps"][4] = json!({"op":"run_script"}));
    replay.corrupt_input();

    replay.should_reject_workflow("run_script");
}

struct SignalReplay {
    dir: tempfile::TempDir,
    workflow: Value,
    input: String,
    sequence: u64,
}

impl SignalReplay {
    fn new(workflow: &str) -> Self {
        Self {
            dir: tempfile::tempdir().unwrap(),
            workflow: serde_json::from_str(workflow).unwrap(),
            input: String::new(),
            sequence: 0,
        }
    }

    fn from_trace(workflow: &str, trace: &str) -> Self {
        let mut replay = Self::new(workflow);
        replay.input = trace.into();
        replay
    }

    fn replay_after_unsupported_event(&mut self) {
        let mut unsupported: Value =
            serde_json::from_str(self.input.lines().last().unwrap()).unwrap();
        unsupported["event"]["schema_version"] = json!(2);
        self.input = format!("{}{unsupported}\n{}", self.input, self.input);
    }

    fn move_numbers_evidence_into_mail_observation(&mut self) {
        let mut frames = self
            .input
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap());
        let mut first = frames.next().unwrap();
        let mut numbers = frames.nth(1).unwrap()["signals"][0].clone();
        numbers["observation_id"] = first["event"]["event_id"].clone();
        numbers["observed_at_ms"] = first["event"]["observed_at_ms"].clone();
        first["signals"].as_array_mut().unwrap().push(numbers);
        self.input = format!("{first}\n");
    }

    fn signal(&mut self, id: &str, name: &str, value: Value) {
        self.sequence += 1;
        let at = self.sequence * 600;
        let frame = json!({
            "event": {"schema_version":1,"session_id":"archive-demo","sequence":self.sequence,
                      "event_id":id,"observed_at_ms":at},
            "signals": [{"name":name,"value":value,"source_app":{"pid":1,"bundle_id":null,"name":"Fictional demo"},
                         "observation_id":id,"observed_at_ms":at}]
        });
        self.input.push_str(&format!("{frame}\n"));
    }

    fn select_reminder(&mut self) {
        self.signal("selected-reminder", "reminders.request_id", json!("P-104"));
    }

    fn mark_ready(&mut self, ready: Value) {
        self.signal("ready-flag", "reminders.ready", ready);
    }

    fn select_archive_item(&mut self) {
        self.signal("selected-archive", "archive.request_id", json!("P-104"));
    }

    fn skip_observation(&mut self) {
        self.sequence += 1;
    }

    fn repeat_input(&mut self) {
        self.input = self.input.repeat(2);
    }

    fn edit_workflow(&mut self, edit: impl FnOnce(&mut Value)) {
        edit(&mut self.workflow);
    }

    fn corrupt_input(&mut self) {
        self.input = "not NDJSON\n".into();
    }

    fn run(&self) -> Result<Vec<u8>, String> {
        let path = self.dir.path().join("workflow.json");
        std::fs::write(&path, self.workflow.to_string()).unwrap();
        let mut output = Vec::new();
        replay::run(
            [
                "--signals".into(),
                "--workflow".into(),
                path.into_os_string(),
            ],
            self.input.as_bytes(),
            &mut output,
        )
        .map_err(|error| error.to_string())?;
        Ok(output)
    }

    #[track_caller]
    fn should_emit(&self, workflow: &str, evidence: [&str; 2], expires_at_ms: u64) {
        let output = self.run().unwrap();
        let actual: Value = serde_json::from_slice(&output).unwrap();
        assert_eq!(actual["schema_version"], 1);
        assert_eq!(actual["workflow_id"], workflow);
        assert_eq!(actual["workflow_version"], 1);
        assert_eq!(actual["request_id"], "P-104");
        assert_eq!(actual["evidence_event_ids"], json!(evidence));
        assert_eq!(actual["expires_at_ms"], expires_at_ms);
    }

    #[track_caller]
    fn should_hold(&self) {
        assert!(self.run().unwrap().is_empty());
    }

    #[track_caller]
    fn should_reject_workflow(&self, message: &str) {
        let error = self.run().unwrap_err();
        assert!(
            error.contains("workflow.json") && error.contains(message),
            "{error}"
        );
    }
}
