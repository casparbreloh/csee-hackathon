use carry_observation::capture::{
    AppIdentity, CaptureSession, Change, FocusedElement, NativeEvent, Observation, Selection,
    Source,
};

fn app(pid: u32) -> AppIdentity {
    AppIdentity {
        pid,
        bundle_id: None,
        name: format!("App {pid}"),
    }
}

fn send(session: &mut CaptureSession, change: Change) -> Option<Observation> {
    session.ingest(
        NativeEvent {
            observed_at_ms: 100,
            change,
        },
        110,
    )
}

fn authorized_session() -> CaptureSession {
    let mut session = CaptureSession::new("scenario-session");
    send(
        &mut session,
        Change::AccessibilityPermission { granted: true },
    );
    send(&mut session, Change::AppActivated { app: app(1) });
    session
}

fn field() -> FocusedElement {
    FocusedElement {
        role: Some("AXTextArea".into()),
        label: Some("Draft".into()),
        value: Some("Invoice INV-118".into()),
    }
}

#[test]
fn permission_revocation_clears_focus_and_rejects_late_focus() {
    let mut session = authorized_session();
    send(
        &mut session,
        Change::WindowFocused {
            app: app(1),
            title: Some("Inbox".into()),
        },
    );
    send(
        &mut session,
        Change::ElementFocused {
            app: app(1),
            element: Some(field()),
        },
    );

    send(
        &mut session,
        Change::AccessibilityPermission { granted: false },
    );
    let late = send(
        &mut session,
        Change::ElementFocused {
            app: app(1),
            element: Some(field()),
        },
    );

    assert!(late.is_none());
    assert!(session.context().window_title.is_none());
    assert!(session.context().element.is_none());
    assert_eq!(session.context().accessibility_granted, Some(false));
}

#[test]
fn app_switch_clears_focus_and_rejects_old_app_callbacks() {
    let mut session = authorized_session();
    send(
        &mut session,
        Change::ElementFocused {
            app: app(1),
            element: Some(field()),
        },
    );

    send(&mut session, Change::AppActivated { app: app(2) });
    let late = send(
        &mut session,
        Change::WindowFocused {
            app: app(1),
            title: Some("Old inbox".into()),
        },
    );
    let old_failure = send(
        &mut session,
        Change::AccessibilityUnavailable {
            app: app(1),
            reason: "stale".into(),
        },
    );

    assert!(late.is_none());
    assert!(old_failure.is_none());
    assert_eq!(session.context().app, Some(app(2)));
    assert!(session.context().element.is_none());
    assert!(session.context().window_title.is_none());
    assert!(session.context().accessibility_error.is_none());
}

#[test]
fn selection_events_require_an_active_authorized_app() {
    let mut session = authorized_session();
    let selection = Change::SelectionChanged {
        app: app(1),
        window_title: Some("Carry Observation Requests".into()),
        selection: Selection::Selected("P-104".into()),
    };

    let delivered = send(&mut session, selection.clone()).unwrap();
    assert_eq!(delivered.change, selection);

    send(&mut session, Change::AppActivated { app: app(2) });
    assert!(send(&mut session, selection.clone()).is_none());

    send(&mut session, Change::AppActivated { app: app(1) });
    send(
        &mut session,
        Change::AccessibilityPermission { granted: false },
    );
    assert!(send(&mut session, selection).is_none());
}

#[test]
fn new_window_and_missing_element_clear_old_element_context() {
    let mut session = authorized_session();
    send(
        &mut session,
        Change::ElementFocused {
            app: app(1),
            element: Some(field()),
        },
    );

    send(
        &mut session,
        Change::WindowFocused {
            app: app(1),
            title: Some("New window".into()),
        },
    );

    assert!(session.context().element.is_none());

    send(
        &mut session,
        Change::ElementFocused {
            app: app(1),
            element: Some(field()),
        },
    );
    send(
        &mut session,
        Change::ElementFocused {
            app: app(1),
            element: None,
        },
    );

    assert!(session.context().element.is_none());
    assert_eq!(
        session.context().window_title.as_deref(),
        Some("New window")
    );
}

#[test]
fn unavailable_data_clears_existing_focus_and_recovers_on_a_fresh_snapshot() {
    let mut session = authorized_session();
    send(
        &mut session,
        Change::WindowFocused {
            app: app(1),
            title: Some("Inbox".into()),
        },
    );
    send(
        &mut session,
        Change::ElementFocused {
            app: app(1),
            element: Some(field()),
        },
    );

    send(
        &mut session,
        Change::AccessibilityUnavailable {
            app: app(1),
            reason: "cannot complete".into(),
        },
    );

    assert!(session.context().element.is_none());
    assert!(session.context().window_title.is_none());
    assert_eq!(
        session.context().accessibility_error.as_deref(),
        Some("cannot complete")
    );

    send(
        &mut session,
        Change::WindowFocused {
            app: app(1),
            title: Some("Recovered".into()),
        },
    );

    assert!(session.context().accessibility_error.is_none());
    assert_eq!(session.context().window_title.as_deref(), Some("Recovered"));
}

#[test]
fn event_sequence_orders_delivery_even_if_wall_clock_moves_backwards() {
    let mut session = authorized_session();
    let first = session
        .ingest(
            NativeEvent {
                observed_at_ms: 90,
                change: Change::AppActivated { app: app(2) },
            },
            95,
        )
        .unwrap();
    let second = session
        .ingest(
            NativeEvent {
                observed_at_ms: 80,
                change: Change::AppActivated { app: app(1) },
            },
            85,
        )
        .unwrap();

    assert_eq!(first.sequence + 1, second.sequence);
    assert_ne!(first.event_id, second.event_id);
    assert_eq!(second.observed_at_ms, 80);
    assert_eq!(second.captured_at_ms, 85);
    assert_eq!(session.context().updated_at_ms, Some(80));
}

#[test]
fn normalized_json_round_trip_preserves_ordinary_editable_values_and_provenance() {
    let mut session = authorized_session();
    let event = send(
        &mut session,
        Change::ElementFocused {
            app: app(1),
            element: Some(field()),
        },
    )
    .unwrap();

    let json = serde_json::to_string(&event).unwrap();
    let decoded: Observation = serde_json::from_str(&json).unwrap();

    assert_eq!(decoded, event);
    assert_eq!(decoded.schema_version, 1);
    assert_eq!(decoded.source, Source::LiveMacos);
    assert!(json.contains("Invoice INV-118"));
}

#[test]
fn no_focus_is_accepted_until_permission_has_been_reported() {
    let mut session = CaptureSession::new("unknown-permission");
    send(&mut session, Change::AppActivated { app: app(1) });

    let event = send(
        &mut session,
        Change::WindowFocused {
            app: app(1),
            title: Some("Inbox".into()),
        },
    );

    assert!(event.is_none());
    assert_eq!(session.context().accessibility_granted, None);
}
