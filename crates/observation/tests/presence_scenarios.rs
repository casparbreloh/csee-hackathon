use std::{io::Cursor, sync::mpsc, time::Duration};

use carry_observation::{
    capture::{AppIdentity, CaptureSession, CellRange, Change, Field, NativeEvent, TableSnapshot},
    changes::{ChangeApp, ChangeConfig, ChangeEvent, Edit, Presence, Presences, Spot},
    live_source::{LiveSource, SourceStatus, WatchConfig},
    request_profiles::RequestProfiles,
};

const DEADLINE: Duration = Duration::from_secs(5);
const ROOT: &str = "/Users/fictional";
const CELLS: &str = include_str!("fixtures/changes/cells.observations.ndjson");

struct Desk {
    capture: CaptureSession,
    presences: Presences,
    foreground: Option<&'static str>,
    time_ms: u64,
    seen: Vec<Presence>,
}

impl Desk {
    fn start() -> Self {
        Self::with(ChangeConfig::new().with_file_root(ROOT))
    }

    fn with(config: ChangeConfig) -> Self {
        let mut desk = Self {
            capture: CaptureSession::new("desk"),
            presences: Presences::new(config),
            foreground: None,
            time_ms: 40_000,
            seen: Vec::new(),
        };
        desk.observe(Change::AccessibilityPermission { granted: true });
        desk
    }

    fn observe(&mut self, change: Change) {
        self.time_ms += 100;
        if let Some(event) = self.capture.ingest(
            NativeEvent {
                observed_at_ms: self.time_ms,
                change,
            },
            self.time_ms,
        ) {
            self.seen.extend(self.presences.observe(&event));
        }
    }

    fn switch_to(&mut self, name: &'static str) {
        if self.foreground != Some(name) {
            self.foreground = Some(name);
            self.observe(Change::AppActivated { app: app(name) });
        }
    }

    fn select(&mut self, selection: CellRange) {
        self.switch_to("Numbers");
        self.observe(Change::TableRead {
            app: app("Numbers"),
            window_title: Some("Workshop".into()),
            table: TableSnapshot {
                document: "Workshop".into(),
                table: "Repairs".into(),
                header_rows: 1,
                selection: Some(selection),
                rows: REPAIRS
                    .iter()
                    .map(|row| row.iter().map(|cell| (*cell).to_owned()).collect())
                    .collect(),
            },
        });
    }

    fn select_row(&mut self, row: usize) {
        self.select(CellRange {
            row,
            column: 3,
            rows: 1,
            columns: 1,
        });
    }

    fn focus(&mut self, name: &'static str, window: &str, field: Field) {
        self.switch_to(name);
        self.observe(Change::FieldFocused {
            app: app(name),
            window_title: Some(window.into()),
            field,
        });
    }

    fn select_file(&mut self, path: &str) {
        self.switch_to("Finder");
        self.observe(Change::FileSelected {
            app: app("Finder"),
            path: path.into(),
        });
    }

    fn spots(&self) -> Vec<Spot> {
        self.seen
            .iter()
            .map(|presence| presence.at.clone())
            .collect()
    }
}

const REPAIRS: &[&[&str]] = &[
    &["Bench", "Ticket", "Device", "Status"],
    &["B2", "R-1", "Kettle", "Triaged"],
    &["B2", "R-2", "Toaster", ""],
    &["B7", "R-3", "Lamp", ""],
];

fn app(name: &str) -> AppIdentity {
    let (pid, bundle_id) = match name {
        "Numbers" => (31, "com.apple.Numbers"),
        "Finder" => (32, "com.apple.finder"),
        "Terminal" => (33, "com.apple.Terminal"),
        _ => (34, "com.example.intake"),
    };
    AppIdentity {
        pid,
        bundle_id: Some(bundle_id.into()),
        name: name.into(),
    }
}

fn text_field(label: Option<&str>, subrole: Option<&str>) -> Field {
    Field {
        role: Some("AXTextField".into()),
        subrole: subrole.map(str::to_owned),
        label: label.map(str::to_owned),
        value: Some(String::new()),
    }
}

fn row(key: &str) -> Spot {
    Spot::Row {
        document: "Workshop".into(),
        table: "Repairs".into(),
        row_key: key.into(),
    }
}

fn field(label: &str) -> Spot {
    Spot::Field {
        label: label.into(),
    }
}

fn file(folder: &str, name: &str) -> Spot {
    Spot::File {
        folder: folder.into(),
        name: name.into(),
    }
}

#[test]
fn selecting_a_body_row_names_it_by_the_key_column() {
    let mut desk = Desk::start();
    desk.select_row(2);
    desk.select_row(3);

    assert_eq!(desk.spots(), [row("R-2"), row("R-3")]);
    let first = &desk.seen[0];
    assert_eq!(
        first.app,
        ChangeApp {
            bundle_id: Some("com.apple.Numbers".into()),
            name: "Numbers".into(),
        }
    );
    assert_eq!(first.window.as_deref(), Some("Workshop"));
    assert_eq!((first.session_id.as_str(), first.at_ms), ("desk", 40_300));
}

#[test]
fn a_header_or_a_selection_across_rows_is_nowhere() {
    let mut desk = Desk::start();
    desk.select_row(0);
    desk.select(CellRange {
        row: 1,
        column: 0,
        rows: 2,
        columns: 1,
    });

    assert_eq!(desk.spots(), []);
}

#[test]
fn the_same_spot_twice_is_one_presence_until_the_user_leaves_and_returns() {
    let mut desk = Desk::start();
    desk.select_row(2);
    desk.select(CellRange {
        row: 2,
        column: 0,
        rows: 1,
        columns: 4,
    });
    desk.switch_to("Finder");
    desk.select_row(2);

    assert_eq!(desk.spots(), [row("R-2"), row("R-2")]);
}

#[test]
fn focusing_a_labelled_field_names_its_window_and_label() {
    let mut desk = Desk::start();
    desk.focus("Intake", "Request R-501", text_field(Some("Owner"), None));
    desk.focus("Intake", "Request R-502", text_field(Some("Owner"), None));

    assert_eq!(desk.spots(), [field("Owner"), field("Owner")]);
    let windows: Vec<_> = desk.seen.iter().map(|p| p.window.as_deref()).collect();
    assert_eq!(windows, [Some("Request R-501"), Some("Request R-502")]);
}

#[test]
fn secure_unlabelled_denied_and_numbers_fields_are_nowhere() {
    let mut desk = Desk::start();
    desk.focus(
        "Intake",
        "Sign in",
        text_field(Some("Password"), Some("AXSecureTextField")),
    );
    desk.focus("Intake", "Request R-501", text_field(None, None));
    desk.focus("Terminal", "Shell", text_field(Some("Command"), None));
    desk.focus("Numbers", "Workshop", text_field(Some("Cell"), None));

    assert_eq!(desk.spots(), []);
}

#[test]
fn selecting_a_file_under_the_root_names_its_folder() {
    let mut desk = Desk::start();
    desk.select_file("/Users/fictional/Scans/Inbox/Scan-03.pdf");
    desk.select_file("/Users/fictional/Scan-09.pdf");

    assert_eq!(
        desk.spots(),
        [file("Scans/Inbox", "Scan-03.pdf"), file("", "Scan-09.pdf")]
    );
}

#[test]
fn files_outside_the_root_hidden_or_partial_are_nowhere() {
    let mut desk = Desk::start();
    desk.select_file("/Volumes/Archive/Scan-03.pdf");
    desk.select_file("/Users/fictional/.Trash/Scan-03.pdf");
    desk.select_file("/Users/fictional/Scans/Scan-04.pdf.part");
    desk.select_file("/Users/fictional/Library/Scan-05.pdf");
    desk.select_file("/Users/fictional/Scans/Inbox/");

    assert_eq!(desk.spots(), []);
}

#[test]
fn without_permission_nothing_is_located() {
    let mut desk = Desk::start();
    desk.observe(Change::AccessibilityPermission { granted: false });
    desk.select_row(2);
    desk.focus("Intake", "Request R-501", text_field(Some("Owner"), None));

    assert_eq!(desk.spots(), []);
}

fn changes_config() -> WatchConfig {
    WatchConfig::new(RequestProfiles::default())
        .with_changes(ChangeConfig::new().with_file_root(ROOT))
}

fn finished(source: &LiveSource) -> (Vec<ChangeEvent>, Vec<Presence>) {
    assert_eq!(source.wait(DEADLINE), SourceStatus::Finished);
    (
        std::iter::from_fn(|| source.try_recv_change()).collect(),
        std::iter::from_fn(|| source.try_recv_presence()).collect(),
    )
}

#[test]
fn recorded_capture_yields_the_third_row_after_two_edits() {
    let source =
        LiveSource::replay_observations(changes_config(), Cursor::new(CELLS), Duration::ZERO);

    let (changes, presences) = finished(&source);

    let keys: Vec<_> = changes
        .iter()
        .filter_map(|event| match &event.change {
            Edit::Cell { row_key, .. } => Some(row_key.as_str()),
            _ => None,
        })
        .collect();
    let rows: Vec<_> = presences
        .iter()
        .filter_map(|presence| match &presence.at {
            Spot::Row { row_key, .. } => Some(row_key.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(keys, ["R-301", "R-302"]);
    assert_eq!(rows.last(), Some(&"R-303"));
}

#[test]
fn change_replay_carries_presences_in_order_and_wakes_for_each() {
    let presence = Presence {
        session_id: "replay".into(),
        at_ms: 52_000,
        app: ChangeApp {
            bundle_id: Some("com.apple.finder".into()),
            name: "Finder".into(),
        },
        window: None,
        at: file("Scans/Inbox", "Scan-03.pdf"),
    };
    let change = ChangeEvent {
        session_id: "replay".into(),
        sequence: 1,
        at_ms: 51_000,
        app: presence.app.clone(),
        window: None,
        change: Edit::FileMove {
            name: "Scan-02.pdf".into(),
            from_folder: "Scans/Inbox".into(),
            to_folder: "Scans/Filed".into(),
        },
    };
    let ndjson = [
        serde_json::to_string(&change).unwrap(),
        serde_json::to_string(&presence).unwrap(),
    ]
    .join("\n");
    let (wake, woke) = mpsc::channel();
    let config = changes_config().on_trigger(move || {
        let _ = wake.send(());
    });

    let source = LiveSource::replay_changes(config, Cursor::new(ndjson), Duration::ZERO);

    assert_eq!(finished(&source), (vec![change], vec![presence]));
    assert_eq!(woke.try_iter().count(), 2);
}
