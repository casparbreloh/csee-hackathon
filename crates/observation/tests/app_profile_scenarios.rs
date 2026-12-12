use carry_observation::app_profiles::{AppProfiles, NamedSignal, ScopedSnapshot};
use serde_json::{Value, json};

const PROFILE: &str = include_str!("../profiles/reminders.v1.json");
const SNAPSHOTS: &str = include_str!("fixtures/profiles/reminders-snapshots.ndjson");
const SIGNALS: &str = include_str!("fixtures/profiles/reminders-signals.ndjson");

#[test]
fn the_fourth_app_emits_typed_signals_with_the_original_evidence() {
    let replay = ProfileReplay::new();

    replay.should_match_shared_signals(0);
}

#[test]
fn two_matching_fields_do_not_prove_a_request_id() {
    let replay = ProfileReplay::new();

    replay.should_match_shared_signals(1);
}

#[test]
fn a_similar_field_label_does_not_prove_a_request_id() {
    let replay = ProfileReplay::new();

    replay.should_match_shared_signals(2);
}

#[test]
fn a_matching_field_outside_the_selected_reminder_is_not_used() {
    let mut replay = ProfileReplay::new();
    replay.move_request_field_to_window_root();

    replay.should_emit_unknown_request_and_known_readiness();
}

#[test]
fn a_value_without_the_exact_suffix_does_not_prove_a_request_id() {
    let mut replay = ProfileReplay::new();
    replay.remove_intake_suffix();

    replay.should_emit_unknown_request_and_known_readiness();
}

#[test]
fn a_partial_snapshot_does_not_prove_even_an_apparently_unique_value() {
    let mut replay = ProfileReplay::new();
    replay.mark_snapshot_incomplete();

    replay.should_emit_unknown_signals();
}

#[test]
fn a_similarly_named_window_does_not_prove_a_value() {
    let mut replay = ProfileReplay::new();
    replay.switch_to_similarly_named_window();

    replay.should_emit_unknown_signals();
}

#[test]
fn an_unrelated_app_with_the_same_window_and_fields_emits_no_signals() {
    let mut replay = ProfileReplay::new();
    replay.switch_to_unrelated_app();

    replay.should_emit_no_signals();
}

#[test]
fn invalid_typed_content_is_not_coerced() {
    let mut replay = ProfileReplay::new();
    replay.replace_ready_with_non_boolean();

    replay.should_emit_known_request_and_unknown_readiness();
}

#[test]
fn a_profile_edit_can_extract_an_integer_from_the_same_snapshot() {
    let mut replay = ProfileReplay::new();
    replay.capture_priority_value();
    replay.should_emit_known_request_and_unknown_readiness();

    replay.configure_integer_readiness();
    replay.should_emit_priority_as_integer();
}

#[test]
fn an_unsupported_profile_version_is_rejected() {
    let mut replay = ProfileReplay::new();
    replay.use_future_version();

    replay.should_reject_profile("version");
}

#[test]
fn an_unsupported_extraction_type_is_rejected() {
    let mut replay = ProfileReplay::new();
    replay.use_unsupported_type();

    replay.should_reject_profile("variant");
}

#[test]
fn a_misspelled_selector_field_is_rejected_instead_of_broadening_scope() {
    let mut replay = ProfileReplay::new();
    replay.misspell_selector_label();

    replay.should_reject_profile("lable");
}

#[test]
fn an_empty_selector_path_is_rejected() {
    let mut replay = ProfileReplay::new();
    replay.clear_selector_path();

    replay.should_reject_profile("path");
}

#[test]
fn duplicate_signal_names_are_rejected() {
    let mut replay = ProfileReplay::new();
    replay.duplicate_profile();

    replay.should_reject_profile("duplicate signal name");
}

struct ProfileReplay {
    profile: Value,
    snapshots: Vec<Value>,
}

impl ProfileReplay {
    fn new() -> Self {
        Self {
            profile: serde_json::from_str(PROFILE).unwrap(),
            snapshots: SNAPSHOTS
                .lines()
                .map(|line| serde_json::from_str(line).unwrap())
                .collect(),
        }
    }

    fn move_request_field_to_window_root(&mut self) {
        let nodes = self.snapshots[0]["nodes"].as_array_mut().unwrap();
        let request = nodes[0]["children"].as_array_mut().unwrap().remove(0);
        nodes.push(request);
    }

    fn remove_intake_suffix(&mut self) {
        self.snapshots[0]["nodes"][0]["children"][0]["value"] = json!("Request P-104");
    }

    fn mark_snapshot_incomplete(&mut self) {
        self.snapshots[0]["complete"] = json!(false);
    }

    fn switch_to_similarly_named_window(&mut self) {
        self.snapshots[0]["window_title"] = json!("Carry Intake Archive");
    }

    fn switch_to_unrelated_app(&mut self) {
        self.snapshots[0]["source_app"]["bundle_id"] = json!("example.other");
    }

    fn capture_priority_value(&mut self) {
        self.snapshots[0]["nodes"][0]["children"][1]["value"] = json!("2");
    }

    fn configure_integer_readiness(&mut self) {
        self.profile["signals"][1]["extract"]["type"] = json!("integer");
    }

    fn replace_ready_with_non_boolean(&mut self) {
        self.snapshots[0]["nodes"][0]["children"][1]["value"] = json!("yes");
    }

    fn use_future_version(&mut self) {
        self.profile["version"] = json!(2);
    }

    fn use_unsupported_type(&mut self) {
        self.profile["signals"][0]["extract"]["type"] = json!("script");
    }

    fn misspell_selector_label(&mut self) {
        let step = self.profile["signals"][0]["path"][1]
            .as_object_mut()
            .unwrap();
        let label = step.remove("label").unwrap();
        step.insert("lable".into(), label);
    }

    fn clear_selector_path(&mut self) {
        self.profile["signals"][0]["path"] = json!([]);
    }

    fn duplicate_profile(&mut self) {
        let profiles = self.profile["signals"].as_array_mut().unwrap();
        profiles.push(profiles[0].clone());
    }

    fn extract(&self, index: usize) -> Vec<Value> {
        let profiles = AppProfiles::from_json(&self.profile.to_string()).unwrap();
        let snapshot: ScopedSnapshot =
            serde_json::from_value(self.snapshots[index].clone()).unwrap();
        profiles
            .extract(&snapshot)
            .into_iter()
            .map(|signal| serde_json::to_value(signal).unwrap())
            .collect()
    }

    #[track_caller]
    fn should_match_shared_signals(&self, index: usize) {
        let expected: Vec<Value> = SIGNALS
            .lines()
            .skip(index * 2)
            .take(2)
            .map(|line| {
                let signal: NamedSignal = serde_json::from_str(line).unwrap();
                let wire: Value = serde_json::from_str(line).unwrap();
                assert_eq!(serde_json::to_value(signal).unwrap(), wire);
                wire
            })
            .collect();

        assert_eq!(self.extract(index), expected);
    }

    #[track_caller]
    fn should_emit_unknown_signals(&self) {
        self.should_emit_values([Value::Null, Value::Null]);
    }

    #[track_caller]
    fn should_emit_unknown_request_and_known_readiness(&self) {
        self.should_emit_values([Value::Null, json!(true)]);
    }

    #[track_caller]
    fn should_emit_known_request_and_unknown_readiness(&self) {
        self.should_emit_values([json!("P-104"), Value::Null]);
    }

    #[track_caller]
    fn should_emit_priority_as_integer(&self) {
        self.should_emit_values([json!("P-104"), json!(2)]);
    }

    #[track_caller]
    fn should_emit_values(&self, expected: [Value; 2]) {
        let actual: Vec<Value> = self
            .extract(0)
            .into_iter()
            .map(|signal| signal["value"].clone())
            .collect();
        assert_eq!(actual, expected);
    }

    #[track_caller]
    fn should_emit_no_signals(&self) {
        assert!(self.extract(0).is_empty());
    }

    #[track_caller]
    fn should_reject_profile(&self, reason: &str) {
        let error = AppProfiles::from_json(&self.profile.to_string())
            .unwrap_err()
            .to_string();
        assert!(error.contains(reason), "{error}");
    }
}
