//! Approved capture acceptance scenarios, exercised through the shared driver.
//! Synthetic native notifications test processing, not actual macOS delivery.

mod support;

use support::{AccessibilityPermission, CaptureDriver, FocusMetadata};

#[test]
fn switching_apps_keeps_observation_in_sync_with_the_user() {
    let mut capture = CaptureDriver::setup(AccessibilityPermission::Granted);

    capture.switch_to_app("Mail");
    capture.switch_to_app("Invoices");

    capture.should_follow_app_switches(&["Mail", "Invoices"]);
}

#[test]
fn focus_changes_publish_metadata_and_editable_content() {
    let mut capture = CaptureDriver::setup(AccessibilityPermission::Granted);
    capture.activate_app("com.example.mail", "Mail");

    capture.focus_window("Compose");
    capture.focus_element(FocusMetadata {
        role: "AXTextArea",
        label: "Message body",
        editable_value: "Please follow up on invoice INV-118.",
    });

    capture.should_have_focused_window("com.example.mail", "Compose");
    capture.should_have_focused_element("com.example.mail", "AXTextArea", "Message body");
    capture.should_have_focused_element_value("Please follow up on invoice INV-118.");
}

#[test]
fn denied_accessibility_is_explicit_and_app_observation_continues() {
    let mut capture = CaptureDriver::setup(AccessibilityPermission::Denied);

    capture.activate_app("com.example.mail", "Mail");

    capture.should_report_accessibility_permission_required();
    capture.should_have_app_changes(&["com.example.mail"]);
    capture.should_have_no_focus_observations();
}

#[test]
fn restart_after_permission_grant_enables_focus_observation() {
    let mut capture = CaptureDriver::setup(AccessibilityPermission::Denied);
    capture.should_report_accessibility_permission_required();
    capture.stop();

    capture.grant_accessibility_permission();
    capture.start();
    capture.activate_app("com.example.mail", "Mail");
    capture.focus_window("Inbox");

    capture.should_report_accessibility_ready();
    capture.should_have_focused_window("com.example.mail", "Inbox");
}

#[test]
fn unavailable_accessibility_data_clears_stale_focus_and_capture_continues() {
    let mut capture = CaptureDriver::setup(AccessibilityPermission::Granted);
    capture.activate_app("com.example.mail", "Mail");
    capture.focus_window("Inbox");

    capture.activate_app("com.example.invoices", "Invoices");
    capture.make_accessibility_data_unavailable();

    capture.should_report_accessibility_data_unavailable("com.example.invoices");
    capture.should_have_no_current_focus();

    capture.activate_app("com.example.mail", "Mail");
    capture.focus_window("Inbox");

    capture.should_have_focused_window("com.example.mail", "Inbox");
}
