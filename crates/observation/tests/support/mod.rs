//! Synthetic macOS source driver: exercises the real session processor.
//! Native notification delivery is verified separately, not simulated here.

use carry_observation::capture::{
    AppIdentity, CaptureSession, Change, FocusedElement, NativeEvent, Observation, Source,
};
use std::collections::HashSet;

pub struct FocusMetadata<'a> {
    pub role: &'a str,
    pub label: &'a str,
    pub editable_value: &'a str,
}

pub enum AccessibilityPermission {
    Granted,
    Denied,
}

pub struct CaptureDriver {
    session: CaptureSession,
    permission: AccessibilityPermission,
    events: Vec<Observation>,
    current_app: Option<AppIdentity>,
    running: bool,
    clock: u64,
    starts: u32,
}

impl CaptureDriver {
    pub fn setup(permission: AccessibilityPermission) -> Self {
        let mut capture = Self {
            session: CaptureSession::new("fixture-0"),
            permission,
            events: Vec::new(),
            current_app: None,
            running: false,
            clock: 1_000,
            starts: 0,
        };
        capture.start();
        capture
    }

    pub fn start(&mut self) {
        assert!(!self.running);
        self.starts += 1;
        self.session = CaptureSession::new(format!("fixture-{}", self.starts));
        self.events.clear();
        self.current_app = None;
        self.running = true;
        self.send(Change::AccessibilityPermission {
            granted: matches!(self.permission, AccessibilityPermission::Granted),
        });
    }

    pub fn stop(&mut self) {
        self.running = false;
    }

    fn send(&mut self, change: Change) {
        assert!(self.running);
        self.clock += 1;
        if let Some(event) = self.session.ingest(
            NativeEvent {
                observed_at_ms: self.clock,
                change,
            },
            self.clock + 1,
        ) {
            self.events.push(event);
        }
    }

    #[allow(dead_code)]
    pub fn observations(&self) -> &[Observation] {
        &self.events
    }

    pub fn switch_to_app(&mut self, name: &str) {
        self.activate_app(Self::bundle_id(name), name);
    }

    #[track_caller]
    pub fn should_follow_app_switches(&self, names: &[&str]) {
        let bundle_ids: Vec<_> = names.iter().map(|name| Self::bundle_id(name)).collect();
        self.should_have_app_changes(&bundle_ids);
        self.should_have_unique_ids_ordered_sequences_and_timestamps();
        self.should_identify_source_as_live_macos();
    }

    fn bundle_id(name: &str) -> &'static str {
        match name {
            "Mail" => "com.example.mail",
            "Invoices" => "com.example.invoices",
            _ => panic!("unknown capture fixture app: {name}"),
        }
    }

    pub fn activate_app(&mut self, bundle_id: &str, name: &str) {
        let app = AppIdentity {
            pid: if name == "Mail" { 10 } else { 20 },
            bundle_id: Some(bundle_id.into()),
            name: name.into(),
        };
        self.current_app = Some(app.clone());
        self.send(Change::AppActivated { app });
    }

    pub fn focus_window(&mut self, title: &str) {
        self.send(Change::WindowFocused {
            app: self.current_app.clone().unwrap(),
            title: Some(title.into()),
        });
    }

    pub fn focus_element(&mut self, metadata: FocusMetadata<'_>) {
        self.send(Change::ElementFocused {
            app: self.current_app.clone().unwrap(),
            element: Some(FocusedElement {
                role: Some(metadata.role.into()),
                label: Some(metadata.label.into()),
                value: Some(metadata.editable_value.into()),
            }),
        });
    }

    pub fn grant_accessibility_permission(&mut self) {
        self.permission = AccessibilityPermission::Granted;
    }

    pub fn make_accessibility_data_unavailable(&mut self) {
        self.send(Change::AccessibilityUnavailable {
            app: self.current_app.clone().unwrap(),
            reason: "AX API cannot complete".into(),
        });
    }

    #[track_caller]
    pub fn should_have_app_changes(&self, bundle_ids: &[&str]) {
        let actual: Vec<_> = self
            .events
            .iter()
            .filter_map(|event| match &event.change {
                Change::AppActivated { app } => app.bundle_id.as_deref(),
                _ => None,
            })
            .collect();
        assert_eq!(actual, bundle_ids);
        assert_eq!(
            self.session
                .context()
                .app
                .as_ref()
                .and_then(|app| app.bundle_id.as_deref()),
            bundle_ids.last().copied()
        );
    }

    #[track_caller]
    pub fn should_have_unique_ids_ordered_sequences_and_timestamps(&self) {
        assert!(!self.events.is_empty());
        let mut ids = HashSet::new();
        for (index, event) in self.events.iter().enumerate() {
            assert!(ids.insert(&event.event_id), "duplicate event ID");
            assert!(!event.event_id.is_empty());
            assert_eq!(event.session_id, format!("fixture-{}", self.starts));
            assert_eq!(event.schema_version, 1);
            assert_eq!(event.sequence, index as u64 + 1);
            assert!(event.observed_at_ms > 0);
            assert!(event.captured_at_ms >= event.observed_at_ms);
        }
        assert!(
            self.events
                .windows(2)
                .all(|pair| pair[0].observed_at_ms < pair[1].observed_at_ms)
        );
    }

    #[track_caller]
    pub fn should_identify_source_as_live_macos(&self) {
        assert!(!self.events.is_empty());
        assert!(
            self.events
                .iter()
                .all(|event| event.source == Source::LiveMacos)
        );
    }

    #[track_caller]
    pub fn should_have_focused_window(&self, bundle_id: &str, title: &str) {
        assert!(self.events.iter().any(|event| matches!(&event.change,
            Change::WindowFocused { app, title: Some(actual) }
                if app.bundle_id.as_deref() == Some(bundle_id) && actual == title)));
        assert_eq!(self.session.context().window_title.as_deref(), Some(title));
        assert_eq!(
            self.session
                .context()
                .app
                .as_ref()
                .unwrap()
                .bundle_id
                .as_deref(),
            Some(bundle_id)
        );
    }

    #[track_caller]
    pub fn should_have_focused_element(&self, bundle_id: &str, role: &str, label: &str) {
        assert!(self.events.iter().any(|event| matches!(&event.change,
            Change::ElementFocused { app, element: Some(element) }
                if app.bundle_id.as_deref() == Some(bundle_id)
                    && element.role.as_deref() == Some(role)
                    && element.label.as_deref() == Some(label))));
        let element = self
            .session
            .context()
            .element
            .as_ref()
            .expect("current focused element");
        assert_eq!(element.role.as_deref(), Some(role));
        assert_eq!(element.label.as_deref(), Some(label));
    }

    #[track_caller]
    pub fn should_have_focused_element_value(&self, value: &str) {
        assert_eq!(
            self.session
                .context()
                .element
                .as_ref()
                .and_then(|element| element.value.as_deref()),
            Some(value)
        );
        assert!(self.events.iter().any(|event| matches!(&event.change,
            Change::ElementFocused { element: Some(element), .. } if element.value.as_deref() == Some(value))));
    }

    #[track_caller]
    pub fn should_report_accessibility_permission_required(&self) {
        self.should_report_permission(false);
    }

    #[track_caller]
    pub fn should_report_accessibility_ready(&self) {
        self.should_report_permission(true);
    }

    #[track_caller]
    fn should_report_permission(&self, granted: bool) {
        assert_eq!(self.session.context().accessibility_granted, Some(granted));
        assert!(
            self.events
                .iter()
                .any(|event| event.change == Change::AccessibilityPermission { granted })
        );
    }

    #[track_caller]
    pub fn should_have_no_focus_observations(&self) {
        assert!(!self.events.iter().any(|event| matches!(
            event.change,
            Change::WindowFocused { .. } | Change::ElementFocused { .. }
        )));
        self.should_have_no_current_focus();
    }

    #[track_caller]
    pub fn should_report_accessibility_data_unavailable(&self, bundle_id: &str) {
        assert!(self.events.iter().any(|event| matches!(&event.change,
            Change::AccessibilityUnavailable { app, reason }
                if app.bundle_id.as_deref() == Some(bundle_id) && !reason.is_empty())));
        assert!(self.session.context().accessibility_error.is_some());
    }

    #[track_caller]
    pub fn should_have_no_current_focus(&self) {
        assert!(self.session.context().window_title.is_none());
        assert!(self.session.context().element.is_none());
    }
}
