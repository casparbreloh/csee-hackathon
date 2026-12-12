use carry_observation::{
    decision_step::OpenAiDecisionProvider,
    event_workflow::{DecisionMode, SignalFrame, Workflow, WorkflowEngine},
    purchase_trigger::replay,
};
use rig_core::providers::openai::OpenAIConfig;
use rig_http::test_utils::RecordingHttpClient;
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

const AMBIGUOUS: &str = include_str!("../workflows/ambiguous-archive.json");
const AMBIGUOUS_TRACE: &str = include_str!("fixtures/workflows/ambiguous-archive.ndjson");
const RECORD: &str = include_str!("fixtures/workflows/ambiguous-archive.record.json");

#[test]
fn a_configured_decision_replays_through_to_a_candidate_without_a_live_provider() {
    let mut replay = SignalReplay::from_trace(AMBIGUOUS, AMBIGUOUS_TRACE);
    replay.use_decision_record(RECORD);

    replay.should_emit(
        "ambiguous-archive",
        ["archive-demo:1", "archive-demo:3"],
        31000,
    );
}

#[test]
fn an_ambiguous_workflow_is_silent_by_default() {
    SignalReplay::from_trace(AMBIGUOUS, AMBIGUOUS_TRACE).should_hold();
}

#[test]
fn only_the_configured_path_decides_whether_a_selected_branch_continues() {
    let mut replay = SignalReplay::from_trace(AMBIGUOUS, AMBIGUOUS_TRACE);
    replay.use_decision_record(RECORD);
    replay.edit_workflow(|workflow| {
        workflow["steps"][4]["paths"]["ready_for_archive"] = json!("hold")
    });

    replay.should_hold();
}

#[test]
fn a_record_citing_the_future_match_cannot_emit_a_candidate() {
    let mut replay = SignalReplay::from_trace(AMBIGUOUS, AMBIGUOUS_TRACE);
    let mut record: Value = serde_json::from_str(RECORD).unwrap();
    record["response"] = json!(
        r#"{"kind":"select","branch":"ready_for_archive","evidence_ids":["archive-demo:3"]}"#
    );
    replay.use_decision_record(&record.to_string());

    replay.should_hold();
}

#[test]
fn a_later_frame_cannot_supply_missing_decision_evidence_to_the_pending_item() {
    let mut frames: Vec<Value> = AMBIGUOUS_TRACE
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let mut reply = frames[1]["signals"].as_array_mut().unwrap().remove(0);
    reply["observation_id"] = frames[2]["event"]["event_id"].clone();
    reply["observed_at_ms"] = frames[2]["event"]["observed_at_ms"].clone();
    frames[2]["signals"].as_array_mut().unwrap().push(reply);
    let trace = frames
        .iter()
        .map(Value::to_string)
        .collect::<Vec<_>>()
        .join("\n");
    let mut replay = SignalReplay::from_trace(AMBIGUOUS, &trace);
    replay.use_decision_record(RECORD);

    replay.should_hold();
}

#[tokio::test]
async fn the_openai_adapter_sends_only_current_evidence_and_cannot_emit_a_candidate_by_itself() {
    let http = RecordingHttpClient::new(completed_archive_answer().to_string());

    let candidate = replay_with_openai(&http).await.unwrap();

    assert_eq!(
        candidate.evidence_event_ids,
        ["archive-demo:1", "archive-demo:3"]
    );
    let requests = http.requests();
    assert_eq!(requests.len(), 1);
    let body: Value = serde_json::from_slice(&requests[0].body).unwrap();
    assert_eq!(body["model"], "fixture-model");
    assert!(
        body.get("tools")
            .is_none_or(|tools| tools.as_array().is_some_and(Vec::is_empty))
    );
    let body = body.to_string();
    assert!(body.contains("Reviewed and filed"));
    assert!(!body.contains("archive-demo:3"));
    assert!(!body.contains("reminders.request_id"));
}

#[tokio::test]
async fn valid_branch_json_cannot_continue_from_an_unfinished_assistant_answer() {
    let mut answer = completed_archive_answer();
    answer["output"][0]["status"] = json!("in_progress");
    let http = RecordingHttpClient::new(answer.to_string());

    assert!(replay_with_openai(&http).await.is_none());
    assert_eq!(http.requests().len(), 1);
}

#[tokio::test]
async fn valid_branch_json_in_a_refusal_cannot_continue_the_workflow() {
    let mut answer = completed_archive_answer();
    answer["output"][0]["content"] = json!([{"type":"refusal", "refusal":ARCHIVE_SELECTION}]);
    let http = RecordingHttpClient::new(answer.to_string());

    assert!(replay_with_openai(&http).await.is_none());
    assert_eq!(http.requests().len(), 1);
}

const ARCHIVE_SELECTION: &str =
    r#"{"kind":"select","branch":"ready_for_archive","evidence_ids":["archive-demo:2"]}"#;

fn completed_archive_answer() -> Value {
    json!({
        "id": "resp_fixture", "model": "fixture-model", "status": "completed",
        "output": [{"type":"message", "id":"msg_fixture", "role":"assistant", "status":"completed",
            "content":[{"type":"output_text","text":ARCHIVE_SELECTION,"annotations":[]}]}]
    })
}

async fn replay_with_openai(
    http: &RecordingHttpClient,
) -> Option<carry_observation::event_workflow::TriggerCandidate> {
    let mut engine = WorkflowEngine::new(Workflow::from_json(AMBIGUOUS).unwrap()).with_decisions(
        DecisionMode::Live(Box::new(OpenAiDecisionProvider::new(
            OpenAIConfig::new("fixture-key").connect(http.clone()),
            "fixture-model".into(),
        ))),
    );
    let mut frames = AMBIGUOUS_TRACE
        .lines()
        .map(|line| serde_json::from_str::<SignalFrame>(line).unwrap());
    for frame in frames.by_ref().take(2) {
        assert!(engine.ingest(&frame).await.unwrap().is_none());
    }
    engine.ingest(&frames.next().unwrap()).await.unwrap()
}

#[test]
fn each_decision_branch_has_exactly_one_path_even_with_escaped_names() {
    for (first, last) in [("hold", "continue"), ("continue", "hold")] {
        let duplicate = AMBIGUOUS.replace(
            r#""ready_for_archive": "continue""#,
            &format!(r#""ready_for_archive":"{first}", "ready_for_\u0061rchive":"{last}""#),
        );
        assert!(Workflow::from_json(&duplicate).is_err());
    }
}

#[test]
fn every_decision_branch_must_have_a_configured_path() {
    let mut replay = SignalReplay::from_trace(AMBIGUOUS, AMBIGUOUS_TRACE);
    replay.edit_workflow(|workflow| {
        workflow["steps"][4]["paths"] = json!({"ready_for_archive":"continue"})
    });
    replay.corrupt_input();

    replay.should_reject_workflow("decision paths");
}

struct SignalReplay {
    dir: tempfile::TempDir,
    workflow: Value,
    input: String,
    sequence: u64,
    decision_record: Option<std::path::PathBuf>,
}

impl SignalReplay {
    fn new(workflow: &str) -> Self {
        Self {
            dir: tempfile::tempdir().unwrap(),
            workflow: serde_json::from_str(workflow).unwrap(),
            input: String::new(),
            sequence: 0,
            decision_record: None,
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

    fn use_decision_record(&mut self, record: &str) {
        let path = self.dir.path().join("decision.json");
        std::fs::write(&path, record).unwrap();
        self.decision_record = Some(path);
    }

    fn run(&self) -> Result<Vec<u8>, String> {
        let path = self.dir.path().join("workflow.json");
        std::fs::write(&path, self.workflow.to_string()).unwrap();
        let mut args = vec![
            "--signals".into(),
            "--workflow".into(),
            path.into_os_string(),
        ];
        if let Some(record) = &self.decision_record {
            args.extend(["--decision-record".into(), record.clone().into_os_string()]);
        }
        let mut output = Vec::new();
        replay::run(args, self.input.as_bytes(), &mut output).map_err(|error| error.to_string())?;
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
