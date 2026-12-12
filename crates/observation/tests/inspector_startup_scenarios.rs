#[path = "support/inspector_startup.rs"]
mod inspector_startup;

use inspector_startup::{BUNDLED, InspectorStartup};

#[test]
fn a_signal_replay_requires_an_explicit_workflow_definition() {
    InspectorStartup::missing_profile().should_reject_signal_replay_without_workflow();
}

#[test]
fn a_valid_profile_passes_startup_validation() {
    let startup = InspectorStartup::with_profile(
        &BUNDLED.replace("Carry Observation Requests", "Carry Renamed Requests"),
    );

    startup.should_fail_before_capture("Inspector assets missing");
}

#[test]
fn a_missing_profile_reports_the_path_and_read_error_before_capture() {
    InspectorStartup::missing_profile().should_reject_profile("read");
}

#[test]
fn malformed_json_is_rejected_before_capture() {
    InspectorStartup::with_profile("not json").should_reject_profile("expected");
}

#[test]
fn an_unsupported_profile_version_is_rejected_before_capture() {
    let profiles = BUNDLED.replace("\"version\": 1", "\"version\": 2");

    InspectorStartup::with_profile(&profiles)
        .should_reject_profile("unsupported request profile version 2");
}

#[test]
fn a_missing_native_selector_is_rejected_before_capture() {
    let profiles = BUNDLED.replace("    \"summary_role\": \"AXScrollArea\",\n", "");

    InspectorStartup::with_profile(&profiles).should_reject_profile("missing field `summary_role`");
}

#[test]
fn an_empty_window_selector_is_rejected_before_capture() {
    let profiles = BUNDLED.replace(
        "[\"Carry Observation Requests\", \"Carry Observation Requests.csv\"]",
        "[]",
    );

    InspectorStartup::with_profile(&profiles).should_reject_profile("numbers.window_titles");
}

#[test]
fn an_out_of_range_native_selector_is_rejected_before_capture() {
    let profiles = BUNDLED.replace("\"summary_value_index\": 1", "\"summary_value_index\": 2");

    InspectorStartup::with_profile(&profiles).should_reject_profile("summary_value_index");
}
