#[path = "support/inspector.rs"]
mod inspector_support;
#[allow(dead_code)]
mod support;

use inspector_support::InspectorDriver;
use support::{AccessibilityPermission, CaptureDriver, FocusMetadata};

#[test]
fn normalized_capture_events_reach_a_standalone_browser() {
    let mut capture = CaptureDriver::setup(AccessibilityPermission::Granted);
    let mut inspector = InspectorDriver::start();
    inspector.connect();

    capture.activate_app("com.example.mail", "Mail");
    capture.focus_window("Compose");
    capture.focus_element(FocusMetadata {
        role: "AXTextArea",
        label: "Message body",
        editable_value: "Please follow up on invoice INV-118.",
    });
    inspector.publish_observations_from(&capture);

    capture.should_have_focused_element_value("Please follow up on invoice INV-118.");
    inspector.should_receive_exact_observations_from(&capture);
    inspector.should_serve_frontend_and_assets();
    inspector.should_listen_on_loopback_only();
}

#[test]
fn purchase_mode_delivers_the_match_with_its_original_observation_and_evidence() {
    let mut inspector = InspectorDriver::start_purchase();
    inspector.connect();
    inspector.publish_matching_purchase();

    inspector.should_report_purchase_capture_running();
    inspector.should_report_only_purchase_diagnostics(&[(
        6,
        "triggered",
        None,
        &["purchase-match:3", "purchase-match:6"],
    )]);
}

#[test]
fn reconnect_keeps_the_candidate_and_its_original_evidence() {
    let mut inspector = InspectorDriver::start_purchase();
    inspector.publish_matching_purchase();

    inspector.connect();

    inspector
        .should_restore_purchase_step("Candidate ready", &["purchase-match:3", "purchase-match:6"]);
}

#[test]
fn a_mismatch_links_to_the_selection_that_caused_it() {
    let mut inspector = InspectorDriver::start_purchase();
    inspector.publish_mismatching_purchase_with_repeated_reason();

    inspector.connect();

    inspector.should_restore_purchase_step(
        "Request and file IDs differ",
        &[
            "purchase-mismatch:3",
            "purchase-mismatch:6",
            "purchase-mismatch:7",
        ],
    );
}

#[test]
fn a_late_subscriber_can_record_the_rest_of_a_purchase_with_the_same_evidence() {
    let mut inspector = InspectorDriver::start_purchase();
    inspector.publish_purchase_before_final_selection();
    inspector.connect();

    inspector.start_recording_at_subscription(5);
    inspector.publish_remaining_purchase();

    inspector.should_replay_recorded_selection_with_live_evidence();
}

#[test]
fn a_recording_started_before_capture_replays_with_the_startup_profile() {
    let title = "Carry Renamed Requests";
    let mut inspector = InspectorDriver::start_purchase_with_numbers_title(title);
    inspector.prepare_renamed_purchase(title);
    inspector.connect();

    inspector.start_recording_at_subscription(0);
    inspector.publish_remaining_purchase();

    inspector.should_replay_recorded_selection_with_live_evidence();
}

#[test]
fn purchase_mode_matches_the_renamed_numbers_window_from_the_startup_profile() {
    let mut inspector =
        InspectorDriver::start_purchase_with_numbers_title("Carry Renamed Requests");
    inspector.connect();
    inspector.publish_purchase_with_numbers_title("Carry Renamed Requests");

    inspector.should_report_purchase_capture_running();
    inspector.should_report_only_purchase_diagnostics(&[(
        6,
        "triggered",
        None,
        &["purchase-match:3", "purchase-match:6"],
    )]);
}

#[test]
fn bundled_profile_does_not_match_the_renamed_numbers_window() {
    let mut inspector = InspectorDriver::start_purchase();
    inspector.connect();
    inspector.publish_purchase_with_numbers_title("Carry Renamed Requests");

    inspector.should_report_purchase_capture_running();
    inspector.should_report_only_purchase_diagnostics(&[]);
}

#[test]
fn purchase_mode_emits_changed_holds_but_not_repeated_reasons() {
    let mut inspector = InspectorDriver::start_purchase();
    inspector.connect();
    inspector.publish_mismatching_purchase_with_repeated_reason();

    inspector.should_report_purchase_capture_running();
    inspector.should_report_only_purchase_diagnostics(&[
        (
            5,
            "held",
            Some("already_selected_matching_file"),
            &["purchase-mismatch:3"],
        ),
        (
            6,
            "held",
            Some("id_mismatch"),
            &["purchase-mismatch:3", "purchase-mismatch:5"],
        ),
    ]);
}

#[test]
fn standard_mode_does_not_evaluate_the_purchase_trigger() {
    let mut inspector = InspectorDriver::start();
    inspector.connect();
    inspector.publish_matching_purchase();

    inspector.should_report_capture_running();
    inspector.should_report_only_purchase_diagnostics(&[]);
}

#[test]
fn the_inspector_can_load_inside_an_external_iframe() {
    let mut inspector = InspectorDriver::start();

    inspector.should_allow_embedded_page();
    inspector.connect();
    inspector.should_report_capture_running();
}

#[test]
fn another_website_cannot_read_the_local_event_stream() {
    let mut inspector = InspectorDriver::start();

    inspector.try_connect_from_another_origin();

    inspector.should_reject_cross_origin_subscription();
}

#[test]
fn missing_accessibility_permission_remains_an_event_not_a_stream_failure() {
    let mut capture = CaptureDriver::setup(AccessibilityPermission::Denied);
    let mut inspector = InspectorDriver::start();
    inspector.connect();

    capture.activate_app("com.example.mail", "Mail");
    inspector.publish_observations_from(&capture);

    capture.should_report_accessibility_permission_required();
    capture.should_have_no_focus_observations();
    inspector.should_report_capture_running();
    inspector.should_receive_exact_observations_from(&capture);
}

#[test]
fn a_slow_browser_does_not_block_capture_and_is_told_about_lost_events() {
    let mut inspector = InspectorDriver::start();
    inspector.connect_without_reading();

    inspector.publish_beyond_stream_capacity();

    inspector.should_complete_publishing_within_deadline();
    inspector.should_signal_a_gap_when_reading_resumes();
}

#[test]
fn reconnect_receives_future_events_without_replaying_history() {
    let mut capture = CaptureDriver::setup(AccessibilityPermission::Granted);
    let mut inspector = InspectorDriver::start();
    inspector.connect();
    inspector.publish_observations_from(&capture);
    inspector.should_receive_exact_observations_from(&capture);
    inspector.disconnect();
    capture.activate_app("com.example.mail", "Mail");
    inspector.publish_new_observations_from(&capture);

    inspector.connect();
    capture.focus_window("Inbox");
    inspector.publish_new_observations_from(&capture);

    inspector.should_receive_only_latest_observation_from(&capture);
}

#[test]
fn capture_failure_is_distinct_from_a_healthy_idle_stream() {
    let mut inspector = InspectorDriver::start();
    inspector.connect();

    inspector.fail_capture("Native capture helper exited");

    inspector.should_report_capture_failure("Native capture helper exited");
    inspector.reconnect();
    inspector.should_report_capture_failure("Native capture helper exited");
}
