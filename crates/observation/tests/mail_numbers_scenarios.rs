use carry_observation::{
    capture::{AppIdentity, CaptureSession, Change, NativeEvent, Selection},
    mail_numbers::{MailNumbersCorrelation, MailNumbersCorrelator},
};

struct Desktop {
    capture: CaptureSession,
    correlator: MailNumbersCorrelator,
    correlations: Vec<MailNumbersCorrelation>,
    time_ms: u64,
}

impl Desktop {
    fn start() -> Self {
        let mut desktop = Self {
            capture: CaptureSession::new("demo"),
            correlator: MailNumbersCorrelator::default(),
            correlations: Vec::new(),
            time_ms: 0,
        };
        desktop.observe(Change::AccessibilityPermission { granted: true });
        desktop
    }

    fn observe(&mut self, change: Change) {
        self.time_ms += 1;
        let event = self
            .capture
            .ingest(
                NativeEvent {
                    observed_at_ms: self.time_ms,
                    change,
                },
                self.time_ms,
            )
            .unwrap();
        self.correlations.extend(self.correlator.ingest(&event));
    }

    fn activate(&mut self, app: AppIdentity) {
        self.observe(Change::AppActivated { app });
    }

    fn open_mail(&mut self, subject: &str) {
        self.activate(mail());
        self.observe_mail_title(Some(subject));
    }

    fn observe_mail_title(&mut self, title: Option<&str>) {
        self.observe(Change::WindowFocused {
            app: mail(),
            title: title.map(str::to_owned),
        });
    }

    fn select_numbers_request(&mut self, id: &str) {
        self.observe(Change::SelectionChanged {
            app: numbers(),
            window_title: Some("Carry Observation Requests.csv".into()),
            selection: Selection::Selected(id.into()),
        });
    }

    fn should_correlate_once(&self, id: &str, mail_event: &str, numbers_event: &str) {
        assert_eq!(
            self.correlations,
            [MailNumbersCorrelation {
                request_id: id.into(),
                evidence_event_ids: [mail_event.into(), numbers_event.into()],
            }]
        );
    }

    fn should_not_correlate(&self) {
        assert!(self.correlations.is_empty());
    }
}

fn mail() -> AppIdentity {
    AppIdentity {
        pid: 1,
        bundle_id: Some("com.apple.mail".into()),
        name: "Mail".into(),
    }
}

fn numbers() -> AppIdentity {
    AppIdentity {
        pid: 2,
        bundle_id: Some("com.apple.iWork.Numbers".into()),
        name: "Numbers".into(),
    }
}

#[test]
fn matching_mail_and_numbers_correlate_once_without_finder() {
    let mut desktop = Desktop::start();

    desktop.open_mail("Carry Purchase Request P-104");
    desktop.activate(numbers());
    desktop.select_numbers_request("P-104");
    desktop.select_numbers_request("P-104");

    desktop.should_correlate_once("P-104", "demo:3", "demo:5");
}

#[test]
fn mismatched_request_ids_do_not_correlate() {
    let mut desktop = Desktop::start();

    desktop.open_mail("Carry Purchase Request P-105");
    desktop.activate(numbers());
    desktop.select_numbers_request("P-104");

    desktop.should_not_correlate();
}

#[test]
fn mail_without_a_request_id_clears_previous_evidence() {
    let mut desktop = Desktop::start();

    desktop.open_mail("Carry Purchase Request P-104");
    desktop.observe_mail_title(Some("Carry Purchase Request"));
    desktop.activate(numbers());
    desktop.select_numbers_request("P-104");

    desktop.should_not_correlate();
}

#[test]
fn mail_title_with_multiple_ids_is_not_a_supported_subject() {
    let mut desktop = Desktop::start();

    desktop.open_mail("Carry Purchase Request P-104 P-105");
    desktop.activate(numbers());
    desktop.select_numbers_request("P-104");

    desktop.should_not_correlate();
}

#[test]
fn a_later_visit_to_numbers_cannot_reuse_mail_evidence() {
    let mut desktop = Desktop::start();

    desktop.open_mail("Carry Purchase Request P-104");
    desktop.activate(numbers());
    desktop.select_numbers_request("P-105");
    desktop.activate(numbers());
    desktop.select_numbers_request("P-104");

    desktop.should_not_correlate();
}

#[test]
fn stale_mail_evidence_does_not_correlate() {
    let mut desktop = Desktop::start();

    desktop.open_mail("Carry Purchase Request P-104");
    desktop.time_ms += 31_000;
    desktop.activate(numbers());
    desktop.select_numbers_request("P-104");

    desktop.should_not_correlate();
}
