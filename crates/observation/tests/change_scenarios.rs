use std::{io::Cursor, sync::mpsc, time::Duration};

use carry_observation::{
    capture::{AppIdentity, CaptureSession, CellRange, Change, Field, NativeEvent, TableSnapshot},
    changes::{ChangeApp, ChangeConfig, ChangeEvent, Changes, Edit},
    live_source::{LiveSource, SourceStatus, WatchConfig},
    request_profiles::RequestProfiles,
};

const DEADLINE: Duration = Duration::from_secs(5);
const ROOT: &str = "/Users/fictional";
const FIELDS: &str = include_str!("fixtures/changes/fields.observations.ndjson");
const FIELD_CHANGES: &str = include_str!("fixtures/changes/fields.changes.ndjson");
const CELLS: &str = include_str!("fixtures/changes/cells.observations.ndjson");
const CELL_CHANGES: &str = include_str!("fixtures/changes/cells.changes.ndjson");
const FILES: &str = include_str!("fixtures/changes/files.observations.ndjson");
const FILE_CHANGES: &str = include_str!("fixtures/changes/files.changes.ndjson");
const DISAGREEING: &str = include_str!("fixtures/changes/disagreeing.observations.ndjson");
const DISAGREEING_CHANGES: &str = include_str!("fixtures/changes/disagreeing.changes.ndjson");
const UNCHANGED: &str = include_str!("fixtures/changes/unchanged.observations.ndjson");
const SECURE: &str = include_str!("fixtures/changes/secure.observations.ndjson");

struct Desk {
    capture: CaptureSession,
    changes: Changes,
    foreground: Option<&'static str>,
    time_ms: u64,
    events: Vec<ChangeEvent>,
}

impl Desk {
    fn start() -> Self {
        Self::with(ChangeConfig::new().with_file_root(ROOT))
    }

    fn with(config: ChangeConfig) -> Self {
        let mut desk = Self {
            capture: CaptureSession::new("desk"),
            changes: Changes::new(config),
            foreground: None,
            time_ms: 20_000,
            events: Vec::new(),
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
            self.events.extend(self.changes.observe(&event));
        }
    }

    fn switch_to(&mut self, name: &'static str) {
        if self.foreground != Some(name) {
            self.foreground = Some(name);
            self.observe(Change::AppActivated { app: app(name) });
        }
    }

    fn focus(&mut self, name: &'static str, window: &str, field: Field) {
        self.switch_to(name);
        self.observe(Change::FieldFocused {
            app: app(name),
            window_title: Some(window.into()),
            field,
        });
    }

    fn type_into(&mut self, text: &str) {
        let app = app(self.foreground.unwrap());
        let mut typed = String::new();
        for character in text.chars() {
            typed.push(character);
            self.observe(Change::FieldValue {
                app: app.clone(),
                value: Some(typed.clone()),
            });
        }
    }

    fn leave(&mut self, value: Option<&str>) {
        self.observe(Change::FieldLeft {
            app: app(self.foreground.unwrap()),
            value: value.map(str::to_owned),
        });
    }

    fn read_table(&mut self, rows: &[&[&str]], selected: (usize, usize)) {
        self.switch_to("Numbers");
        self.observe(Change::TableRead {
            app: app("Numbers"),
            window_title: Some("Carry Requests".into()),
            table: TableSnapshot {
                document: "Carry Requests".into(),
                table: "Requests".into(),
                header_rows: 1,
                selection: Some(CellRange {
                    row: selected.0,
                    column: selected.1,
                    rows: 1,
                    columns: 1,
                }),
                rows: rows
                    .iter()
                    .map(|row| row.iter().map(|cell| (*cell).to_owned()).collect())
                    .collect(),
            },
        });
    }

    fn move_file(&mut self, from: &str, to: &str) {
        self.observe(Change::FileMoved {
            from: from.into(),
            to: to.into(),
        });
    }

    fn edits(&self) -> Vec<Edit> {
        self.events
            .iter()
            .map(|event| event.change.clone())
            .collect()
    }
}

fn app(name: &str) -> AppIdentity {
    let (pid, bundle_id) = match name {
        "TextEdit" => (21, "com.apple.TextEdit"),
        "Reminders" => (22, "com.apple.reminders"),
        "Numbers" => (23, "com.apple.Numbers"),
        "Finder" => (24, "com.apple.finder"),
        "Terminal" => (25, "com.apple.Terminal"),
        "1Password" => (26, "com.1password.1password"),
        _ => (27, "com.example.intake"),
    };
    AppIdentity {
        pid,
        bundle_id: Some(bundle_id.into()),
        name: name.into(),
    }
}

fn text_field(label: &str, value: &str) -> Field {
    Field {
        role: Some("AXTextField".into()),
        subrole: None,
        label: Some(label.into()),
        value: Some(value.into()),
    }
}

fn password_field(value: &str) -> Field {
    Field {
        role: Some("AXTextField".into()),
        subrole: Some("AXSecureTextField".into()),
        label: Some("Password".into()),
        value: Some(value.into()),
    }
}

fn field(label: &str, before: &str, after: &str) -> Edit {
    Edit::Field {
        label: Some(label.into()),
        role: Some("AXTextField".into()),
        before: before.into(),
        after: after.into(),
    }
}

fn cell(row_key: &str, column: &str, before: &str, after: &str) -> Edit {
    Edit::Cell {
        document: "Carry Requests".into(),
        table: "Requests".into(),
        row_key: row_key.into(),
        column: column.into(),
        before: before.into(),
        after: after.into(),
    }
}

fn file_move(name: &str, from: &str, to: &str) -> Edit {
    Edit::FileMove {
        name: name.into(),
        from_folder: from.into(),
        to_folder: to.into(),
    }
}

const REQUESTS: &[&[&str]] = &[
    &["Team", "ID", "Category", "Queue"],
    &["Ops", "R-301", "Software", "Inbox"],
    &["Ops", "R-302", "Software", "Inbox"],
    &["Lab", "R-303", "Hardware", "Inbox"],
];

const REVIEWED: &[&[&str]] = &[
    &["Team", "ID", "Category", "Queue"],
    &["Ops", "R-301", "Software", "Inbox"],
    &["Ops", "R-302", "Software", "Vendor review"],
    &["Lab", "R-303", "Hardware", "Inbox"],
];

#[test]
fn keystrokes_stay_quiet_until_focus_leaves_the_field_then_one_change_commits() {
    let mut desk = Desk::start();
    desk.focus("Intake", "Request R-201", text_field("Owner", ""));
    desk.type_into("Mira Okafor");
    assert_eq!(desk.events, []);

    desk.focus("Intake", "Request R-201", text_field("Status", "Open"));

    assert_eq!(desk.edits(), [field("Owner", "", "Mira Okafor")]);
    let event = &desk.events[0];
    assert_eq!(
        event.app,
        ChangeApp {
            bundle_id: Some("com.example.intake".into()),
            name: "Intake".into(),
        }
    );
    assert_eq!(event.window.as_deref(), Some("Request R-201"));
    assert_eq!((event.session_id.as_str(), event.sequence), ("desk", 1));
}

#[test]
fn leaving_the_app_or_the_window_commits_the_value_read_on_the_way_out() {
    let mut desk = Desk::start();
    desk.focus("TextEdit", "Notes", text_field("Body", "Draft"));
    desk.leave(Some("Draft approved"));
    desk.switch_to("Reminders");
    desk.focus("Reminders", "Carry Intake", text_field("Title", "Call"));
    desk.type_into("Call vendor");
    desk.observe(Change::WindowFocused {
        app: app("Reminders"),
        title: Some("Archive".into()),
    });

    assert_eq!(
        desk.edits(),
        [
            field("Body", "Draft", "Draft approved"),
            field("Title", "Call", "Call vendor"),
        ]
    );
    assert_eq!(
        desk.events.iter().map(|e| e.sequence).collect::<Vec<_>>(),
        [1, 2]
    );
}

#[test]
fn an_unchanged_commit_stays_quiet() {
    let mut desk = Desk::start();
    desk.focus(
        "Intake",
        "Request R-201",
        text_field("Owner", "Mira Okafor"),
    );
    desk.type_into("Mira Okafor");
    desk.leave(Some("Mira Okafor"));

    assert_eq!(desk.events, []);
}

#[test]
fn secure_fields_and_denylisted_apps_produce_nothing() {
    let mut desk = Desk::start();
    desk.focus("Intake", "Sign in", password_field("hunter2"));
    desk.type_into("fictional-secret");
    desk.leave(Some("fictional-secret"));
    desk.focus("Terminal", "fictional — zsh", text_field("Shell", ""));
    desk.type_into("ls");
    desk.leave(Some("ls"));
    desk.focus("1Password", "Vault", text_field("Note", ""));
    desk.type_into("fictional");
    desk.leave(Some("fictional"));
    desk.switch_to("Finder");

    assert_eq!(desk.events, []);
}

#[test]
fn extra_denied_apps_produce_nothing_either() {
    let mut desk = Desk::with(ChangeConfig::new().deny("com.example.intake"));
    desk.focus("Intake", "Request R-201", text_field("Owner", ""));
    desk.type_into("Mira Okafor");
    desk.leave(Some("Mira Okafor"));

    assert_eq!(desk.events, []);
}

#[test]
fn numbers_cell_editors_are_left_to_the_table_diff() {
    let mut desk = Desk::start();
    desk.focus("Numbers", "Carry Requests", text_field("Cell", "Inbox"));
    desk.type_into("Vendor review");
    desk.leave(Some("Vendor review"));

    assert_eq!(desk.events, []);
}

#[test]
fn a_numbers_edit_names_the_row_key_column_and_values_of_the_cell_left() {
    let mut desk = Desk::start();
    desk.read_table(REQUESTS, (2, 3));
    desk.read_table(REVIEWED, (3, 3));

    assert_eq!(
        desk.edits(),
        [cell("R-302", "Queue", "Inbox", "Vendor review")]
    );
    let event = &desk.events[0];
    assert_eq!(event.app.name, "Numbers");
    assert_eq!(event.window.as_deref(), Some("Carry Requests"));
}

#[test]
fn only_the_cells_selected_in_the_snapshot_are_diffed() {
    let mut desk = Desk::start();
    desk.read_table(REQUESTS, (1, 3));
    desk.read_table(REVIEWED, (3, 3));

    assert_eq!(desk.events, []);
}

#[test]
fn numbers_stays_quiet_without_a_unique_column_or_after_a_shape_change() {
    let ambiguous: &[&[&str]] = &[&["Team", "Queue"], &["Ops", "Inbox"], &["Ops", "Inbox"]];
    let edited: &[&[&str]] = &[&["Team", "Queue"], &["Ops", "Done"], &["Ops", "Inbox"]];
    let mut desk = Desk::start();
    desk.read_table(ambiguous, (1, 1));
    desk.read_table(edited, (2, 1));

    let grown: Vec<&[&str]> = REVIEWED
        .iter()
        .copied()
        .chain([&["Lab", "R-304", "Hardware", "Inbox"][..]])
        .collect();
    desk.read_table(REQUESTS, (2, 3));
    desk.read_table(&grown, (3, 3));

    assert_eq!(desk.events, []);
}

#[test]
fn leaving_numbers_drops_the_snapshot() {
    let mut desk = Desk::start();
    desk.read_table(REQUESTS, (2, 3));
    desk.switch_to("Finder");
    desk.read_table(REVIEWED, (3, 3));

    assert_eq!(desk.events, []);
}

#[test]
fn a_file_move_inside_the_root_is_one_change_and_nothing_outside_it() {
    let mut desk = Desk::start();
    desk.switch_to("Finder");
    desk.move_file(
        "/Users/fictional/Intake/R-401.txt",
        "/Users/fictional/Vendor review/R-401.txt",
    );
    desk.move_file(
        "/Users/fictional/Intake/R-402.txt",
        "/Users/fictional/Archive/2026/R-402.txt",
    );
    desk.move_file(
        "/Users/fictional/R-403.txt",
        "/Users/fictional/Intake/R-403.txt",
    );
    desk.move_file(
        "/Users/other/Intake/R-404.txt",
        "/Users/other/Done/R-404.txt",
    );
    desk.move_file("/Users/fictional/Intake/R-405.txt", "/tmp/R-405.txt");
    desk.move_file(
        "/Users/fictional/Intake/R-406.txt",
        "/Users/fictional/../other/R-406.txt",
    );
    desk.move_file(
        "/Users/fictional/Intake/.R-407.txt",
        "/Users/fictional/Done/.R-407.txt",
    );
    desk.move_file(
        "/Users/fictional/Intake/R-408.txt",
        "/Users/fictional/.Trash/R-408.txt",
    );
    desk.move_file(
        "/Users/fictional/Intake/R-409.txt.part",
        "/Users/fictional/Done/R-409.txt.part",
    );
    desk.move_file(
        "/Users/fictional/Intake/R-410.tmp",
        "/Users/fictional/Done/R-410.tmp",
    );
    desk.move_file(
        "/Users/fictional/Library/Caches/R-412.txt",
        "/Users/fictional/Library/Logs/R-412.txt",
    );
    desk.move_file(
        "/Users/fictional/Intake/R-411.txt",
        "/Users/fictional/Intake/R-411 renamed.txt",
    );

    assert_eq!(
        desk.edits(),
        [
            file_move("R-401.txt", "Intake", "Vendor review"),
            file_move("R-402.txt", "Intake", "Archive/2026"),
            file_move("R-403.txt", "", "Intake"),
        ]
    );
    assert_eq!(desk.events[0].app.name, "Finder");
}

#[test]
fn file_moves_need_a_root_and_an_allowed_foreground_app() {
    let mut rootless = Desk::with(ChangeConfig::new().without_file_root());
    rootless.switch_to("Finder");
    rootless.move_file(
        "/Users/fictional/Intake/R-401.txt",
        "/Users/fictional/Done/R-401.txt",
    );

    let mut terminal = Desk::start();
    terminal.switch_to("Terminal");
    terminal.move_file(
        "/Users/fictional/Intake/R-401.txt",
        "/Users/fictional/Done/R-401.txt",
    );

    assert_eq!(rootless.events, []);
    assert_eq!(terminal.events, []);
}

#[test]
fn a_pause_discards_the_open_field_and_the_table_snapshot() {
    let mut desk = Desk::start();
    desk.focus("Intake", "Request R-201", text_field("Owner", ""));
    desk.type_into("Mira");
    desk.changes.interrupt();
    desk.leave(Some("Mira Okafor"));
    desk.read_table(REQUESTS, (2, 3));
    desk.changes.interrupt();
    desk.read_table(REVIEWED, (3, 3));

    assert_eq!(desk.events, []);
}

#[test]
fn losing_accessibility_discards_the_open_field() {
    let mut desk = Desk::start();
    desk.focus("Intake", "Request R-201", text_field("Owner", ""));
    desk.type_into("Mira");
    desk.observe(Change::AccessibilityPermission { granted: false });
    desk.observe(Change::AccessibilityPermission { granted: true });
    desk.leave(Some("Mira Okafor"));

    assert_eq!(desk.events, []);
}

fn changes_config() -> WatchConfig {
    WatchConfig::new(RequestProfiles::default())
        .with_changes(ChangeConfig::new().with_file_root(ROOT))
}

fn drain(source: LiveSource) -> Vec<ChangeEvent> {
    assert_eq!(source.wait(DEADLINE), SourceStatus::Finished);
    std::iter::from_fn(|| source.try_recv_change()).collect()
}

fn replay_observations(ndjson: &str) -> Vec<ChangeEvent> {
    drain(LiveSource::replay_observations(
        changes_config(),
        Cursor::new(ndjson.to_owned()),
        Duration::ZERO,
    ))
}

fn parse(ndjson: &str) -> Vec<ChangeEvent> {
    ndjson
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

#[test]
fn each_capture_fixture_replays_to_its_recorded_changes() {
    for (observations, changes) in [
        (FIELDS, FIELD_CHANGES),
        (CELLS, CELL_CHANGES),
        (FILES, FILE_CHANGES),
        (DISAGREEING, DISAGREEING_CHANGES),
    ] {
        assert_eq!(replay_observations(observations), parse(changes));
    }
}

#[test]
fn repetition_fixtures_hold_two_consistent_changes_on_different_items() {
    let fields = parse(FIELD_CHANGES);
    assert_eq!(
        fields.iter().map(|e| e.change.clone()).collect::<Vec<_>>(),
        [
            field("Owner", "", "Mira Okafor"),
            field("Owner", "", "Mira Okafor"),
        ]
    );
    assert_ne!(fields[0].window, fields[1].window);
    assert_eq!(
        parse(CELL_CHANGES)
            .into_iter()
            .map(|e| e.change)
            .collect::<Vec<_>>(),
        [
            cell("R-301", "Queue", "Inbox", "Vendor review"),
            cell("R-302", "Queue", "Inbox", "Vendor review"),
        ]
    );
    assert_eq!(
        parse(FILE_CHANGES)
            .into_iter()
            .map(|e| e.change)
            .collect::<Vec<_>>(),
        [
            file_move("R-401.txt", "Intake", "Vendor review"),
            file_move("R-402.txt", "Intake", "Vendor review"),
        ]
    );
}

#[test]
fn unchanged_and_secure_fixtures_replay_to_nothing() {
    assert_eq!(replay_observations(UNCHANGED), []);
    assert_eq!(replay_observations(SECURE), []);
}

#[test]
fn a_session_change_mid_field_commits_nothing() {
    let resumed: String = FIELDS
        .lines()
        .take(5)
        .enumerate()
        .map(|(index, line)| match index {
            4 => line.replace("\"session_id\":\"fields\"", "\"session_id\":\"resumed\""),
            _ => line.to_owned(),
        })
        .map(|line| line + "\n")
        .collect();

    assert_eq!(replay_observations(&resumed), []);
}

#[test]
fn change_ndjson_round_trips_through_the_change_replay() {
    let recorded: String = [
        FIELD_CHANGES,
        CELL_CHANGES,
        FILE_CHANGES,
        DISAGREEING_CHANGES,
    ]
    .concat();
    let replayed = drain(LiveSource::replay_changes(
        changes_config(),
        Cursor::new(recorded.clone()),
        Duration::ZERO,
    ));

    assert_eq!(replayed, parse(&recorded));
    let written: String = replayed
        .iter()
        .map(|event| serde_json::to_string(event).unwrap() + "\n")
        .collect();
    assert_eq!(written, recorded);
}

#[test]
fn each_queued_change_or_presence_wakes_the_reader() {
    let (wake, woke) = mpsc::channel();
    let config = changes_config().on_trigger(move || {
        let _ = wake.send(());
    });
    let source =
        LiveSource::replay_observations(config, Cursor::new(FIELDS.to_owned()), Duration::ZERO);

    woke.recv_timeout(DEADLINE).unwrap();
    assert_eq!(source.wait(DEADLINE), SourceStatus::Finished);
    let changes = std::iter::from_fn(|| source.try_recv_change()).count();
    let presences = std::iter::from_fn(|| source.try_recv_presence()).count();
    assert_eq!(changes, 2);
    assert!(presences > 0);
    assert_eq!(woke.try_iter().count() + 1, changes + presences);
}

#[test]
fn without_change_capture_the_same_stream_yields_no_changes() {
    let source = LiveSource::replay_observations(
        WatchConfig::new(RequestProfiles::default()),
        Cursor::new(FIELDS.to_owned()),
        Duration::ZERO,
    );

    assert_eq!(drain(source), []);
}
