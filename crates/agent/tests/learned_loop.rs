#[path = "support/adapter.rs"]
mod adapter;

use adapter::Spoken;
use carry_agent::{
    Adapter, Applied, Change, Executed, OfferExit, Outcome, Target, Trace,
    live::{Coordinator, Declined, Desk, LiveConfig, Noticed, Offered, RoutineTemplate},
    table::{Edit as Write, Sheet, Table},
    text::{Form, Slot, Text},
};
use carry_observation::{
    changes::{ChangeApp, ChangeConfig, ChangeEvent, Edit, Presence, Spot},
    event_workflow::Workflow,
    live_source::{LiveSource, SourceStatus, Trigger, WatchConfig},
    request_profiles::RequestProfiles,
};
use serde_json::json;
use std::{cell::RefCell, collections::BTreeMap, io::Cursor, rc::Rc, time::Duration};

const NUMBERS: &str = "Numbers";
const FINDER: &str = "Finder";
const INTAKE: &str = "Intake";
const REPAIRS: &str = "Repairs";
const INBOX: &str = "Scans/Inbox";
const FILED: &str = "Scans/Filed";
const SESSION: &str = "bench-live-1";
const DEADLINE: Duration = Duration::from_secs(5);
const NUMBERS_FINDER: &str = include_str!("../../observation/workflows/numbers-finder.json");
const NUMBERS_FINDER_ROUTINE: &str =
    include_str!("../../observation/workflows/numbers-finder.routine.json");

#[derive(Default)]
struct Office {
    front: String,
    window: String,
    tables: BTreeMap<String, Vec<Vec<String>>>,
    forms: BTreeMap<String, Vec<(String, String)>>,
    folders: BTreeMap<String, Vec<String>>,
    log: Vec<String>,
    reads: usize,
}

#[derive(Clone)]
struct Shared(Rc<RefCell<Office>>);

fn grid(rows: &[&[&str]]) -> Vec<Vec<String>> {
    rows.iter()
        .map(|row| row.iter().map(|cell| (*cell).to_owned()).collect())
        .collect()
}

fn office() -> Shared {
    let mut office = Office::default();
    office.tables.insert(
        REPAIRS.into(),
        grid(&[
            &["Ticket", "Device", "Bench", "Status"],
            &["R-1", "Kettle", "B2", ""],
            &["R-2", "Toaster", "B5", ""],
            &["R-3", "Lamp", "B7", ""],
            &["R-4", "Radio", "B2", ""],
        ]),
    );
    office.tables.insert(
        "Purchase requests".into(),
        grid(&[
            &["Request", "Supplier", "Category", "Queue"],
            &["P-100", "Atlas Paper", "New vendor", "Vendor review"],
            &["P-101", "Studio West", "Renewal", "Purchasing"],
            &["P-301", "Harbor Ink", "New vendor", ""],
        ]),
    );
    for window in ["Request R-501", "Request R-502", "Request R-503"] {
        office.forms.insert(
            window.into(),
            vec![
                ("Owner".into(), String::new()),
                ("Queue".into(), String::new()),
                ("Note".into(), "Fictional".into()),
            ],
        );
    }
    office
        .forms
        .insert("Notes".into(), vec![("Body".into(), String::new())]);
    office.folders.insert(
        INBOX.into(),
        vec!["Scan-03.pdf".into(), "Scan-04.pdf".into()],
    );
    office.folders.insert(
        FILED.into(),
        vec!["Scan-01.pdf".into(), "Scan-02.pdf".into()],
    );
    office
        .folders
        .insert("Carry Observation Intake".into(), vec!["P-301.txt".into()]);
    office.folders.insert("Vendor review".into(), Vec::new());
    office.folders.insert("Purchasing".into(), Vec::new());
    Shared(Rc::new(RefCell::new(office)))
}

impl Shared {
    fn front(&self, app: &str) {
        self.0.borrow_mut().front = app.into();
    }

    fn focus(&self, window: &str) {
        let mut office = self.0.borrow_mut();
        office.front = INTAKE.into();
        office.window = window.into();
    }

    fn cell(&self, table: &str, row: &str, column: &str) -> String {
        let office = self.0.borrow();
        let grid = &office.tables[table];
        let at = grid[0].iter().position(|name| name == column).unwrap();
        grid.iter().find(|cells| cells[0] == row).unwrap()[at].clone()
    }

    fn set(&self, row: &str, column: &str, value: &str) {
        let mut office = self.0.borrow_mut();
        let grid = office.tables.get_mut(REPAIRS).unwrap();
        let at = grid[0].iter().position(|name| name == column).unwrap();
        grid.iter_mut().find(|cells| cells[0] == row).unwrap()[at] = value.into();
    }

    fn field(&self, window: &str, label: &str) -> String {
        let office = self.0.borrow();
        office.forms[window]
            .iter()
            .find(|(name, _)| name == label)
            .unwrap()
            .1
            .clone()
    }

    fn files(&self, folder: &str) -> Vec<String> {
        self.0.borrow().folders[folder].clone()
    }

    fn log(&self) -> Vec<String> {
        self.0.borrow().log.clone()
    }

    fn reads(&self) -> usize {
        self.0.borrow().reads
    }
}

impl Desk for Shared {
    type Error = String;

    fn frontmost(&mut self, app: &str) -> bool {
        self.0.borrow().front == app
    }

    fn table(&mut self, _app: &str, table: &str) -> Result<Vec<Vec<String>>, String> {
        let mut office = self.0.borrow_mut();
        office.reads += 1;
        office
            .tables
            .get(table)
            .cloned()
            .ok_or_else(|| format!("no table {table}"))
    }

    fn fields(&mut self, _app: &str) -> Result<Vec<Slot>, String> {
        let mut office = self.0.borrow_mut();
        office.reads += 1;
        let window = office.window.clone();
        Ok(office.forms[&window]
            .iter()
            .map(|(label, value)| Slot {
                label: label.clone(),
                value: value.clone(),
                secure: false,
            })
            .collect())
    }

    fn folder(&mut self, _app: &str, folder: &str) -> Result<Vec<String>, String> {
        let mut office = self.0.borrow_mut();
        office.reads += 1;
        office
            .folders
            .get(folder)
            .cloned()
            .ok_or_else(|| format!("no folder {folder}"))
    }
}

struct Grid(Shared);

impl Sheet for Grid {
    type Error = String;

    fn grid(&mut self, table: &str) -> Result<Vec<Vec<String>>, String> {
        Desk::table(&mut self.0, NUMBERS, table)
    }

    fn write(&mut self, table: &str, edits: &[Write]) -> Result<bool, String> {
        let mut office = self.0.0.borrow_mut();
        let rows = office.tables.get_mut(table).ok_or("no table")?;
        if edits
            .iter()
            .any(|edit| rows[edit.row][edit.column] != edit.before)
        {
            return Ok(false);
        }
        for edit in edits {
            rows[edit.row][edit.column] = edit.value.clone();
        }
        office.log.push(format!("write {table}"));
        Ok(true)
    }
}

struct Fields(Shared);

impl Form for Fields {
    type Error = String;

    fn slots(&mut self) -> Result<Vec<Slot>, String> {
        Desk::fields(&mut self.0, INTAKE)
    }

    fn write(&mut self, label: &str, value: &str) -> Result<(), String> {
        let mut office = self.0.0.borrow_mut();
        let window = office.window.clone();
        let field = office
            .forms
            .get_mut(&window)
            .and_then(|fields| fields.iter_mut().find(|(name, _)| name == label))
            .ok_or("no field")?;
        field.1 = value.into();
        office.log.push(format!("fill {label} in {window}"));
        Ok(())
    }
}

struct Folders(Shared);

impl Folders {
    fn has(&self, folder: &str, name: &str) -> bool {
        self.0
            .0
            .borrow()
            .folders
            .get(folder)
            .is_some_and(|files| files.iter().any(|file| file == name))
    }
}

impl Adapter for Folders {
    type Error = String;

    fn current(&mut self, change: &Change) -> Result<bool, String> {
        let Target::File { name, from, to } = &change.target else {
            return Err("not a file".into());
        };
        Ok(self.has(from, name) && !self.has(to, name))
    }

    fn apply(&mut self, change: &Change) -> Result<bool, String> {
        if !self.current(change)? {
            return Ok(false);
        }
        let Target::File { name, from, to } = &change.target else {
            return Err("not a file".into());
        };
        let mut office = self.0.0.borrow_mut();
        office
            .folders
            .get_mut(from)
            .unwrap()
            .retain(|file| file != name);
        office
            .folders
            .get_mut(to)
            .ok_or("no folder")?
            .push(name.clone());
        office.log.push(format!("move {name}"));
        Ok(true)
    }

    fn holds(&mut self, change: &Change) -> Result<bool, String> {
        let Target::File { name, from, to } = &change.target else {
            return Err("not a file".into());
        };
        Ok(self.has(to, name) && !self.has(from, name))
    }
}

type Made = Result<Box<dyn Adapter<Error = String>>, String>;

fn adapters(office: &Shared) -> impl FnMut(&Change) -> Made + use<> {
    let office = office.clone();
    move |change| {
        Ok(match change.target {
            Target::Cells { .. } => Box::new(Spoken(Table::new(Grid(office.clone())))),
            Target::Text { .. } => Box::new(Spoken(Text::new(Fields(office.clone())))),
            Target::File { .. } => Box::new(Folders(office.clone())),
        })
    }
}

fn verified(applied: &[Applied<String>]) -> bool {
    !applied.is_empty()
        && applied
            .iter()
            .all(|step| matches!(step, Applied::Outcome(Outcome::Verified)))
}

struct Tape {
    session: String,
    sequence: u64,
    lines: Vec<String>,
}

fn app(name: &str) -> ChangeApp {
    ChangeApp {
        bundle_id: Some(format!("com.example.{}", name.to_lowercase())),
        name: name.into(),
    }
}

impl Tape {
    fn new() -> Self {
        Self::in_session(SESSION)
    }

    fn in_session(session: &str) -> Self {
        Self {
            session: session.into(),
            sequence: 0,
            lines: Vec::new(),
        }
    }

    fn change(mut self, at_ms: u64, app_name: &str, window: Option<&str>, change: Edit) -> Self {
        self.sequence += 1;
        let event = ChangeEvent {
            session_id: self.session.clone(),
            sequence: self.sequence,
            at_ms,
            app: app(app_name),
            window: window.map(str::to_owned),
            change,
        };
        self.lines.push(serde_json::to_string(&event).unwrap());
        self
    }

    fn presence(mut self, at_ms: u64, app_name: &str, window: Option<&str>, at: Spot) -> Self {
        let presence = Presence {
            session_id: self.session.clone(),
            at_ms,
            app: app(app_name),
            window: window.map(str::to_owned),
            at,
        };
        self.lines.push(serde_json::to_string(&presence).unwrap());
        self
    }

    fn cell(self, at_ms: u64, row: &str, column: &str, before: &str, after: &str) -> Self {
        self.change(
            at_ms,
            NUMBERS,
            Some("Workshop"),
            Edit::Cell {
                document: "Workshop".into(),
                table: REPAIRS.into(),
                row_key: row.into(),
                column: column.into(),
                before: before.into(),
                after: after.into(),
            },
        )
    }

    fn row(self, at_ms: u64, row: &str) -> Self {
        self.presence(
            at_ms,
            NUMBERS,
            Some("Workshop"),
            Spot::Row {
                document: "Workshop".into(),
                table: REPAIRS.into(),
                row_key: row.into(),
            },
        )
    }

    fn field(self, at_ms: u64, window: &str, label: &str, after: &str) -> Self {
        self.change(
            at_ms,
            INTAKE,
            Some(window),
            Edit::Field {
                label: Some(label.into()),
                role: Some("AXTextField".into()),
                before: String::new(),
                after: after.into(),
            },
        )
    }

    fn focus(self, at_ms: u64, window: &str, label: &str) -> Self {
        self.presence(
            at_ms,
            INTAKE,
            Some(window),
            Spot::Field {
                label: label.into(),
            },
        )
    }

    fn moved(self, at_ms: u64, name: &str) -> Self {
        self.change(
            at_ms,
            FINDER,
            None,
            Edit::FileMove {
                name: name.into(),
                from_folder: INBOX.into(),
                to_folder: FILED.into(),
            },
        )
    }

    fn picked(self, at_ms: u64, name: &str) -> Self {
        self.presence(
            at_ms,
            FINDER,
            None,
            Spot::File {
                folder: INBOX.into(),
                name: name.into(),
            },
        )
    }

    fn replay(&self) -> (Vec<ChangeEvent>, Vec<Presence>) {
        let config = WatchConfig::new(RequestProfiles::default())
            .with_changes(ChangeConfig::new().with_file_root("/Users/fictional"));
        let source = LiveSource::replay_changes(
            config,
            Cursor::new(self.lines.join("\n").into_bytes()),
            Duration::ZERO,
        );
        assert_eq!(source.wait(DEADLINE), SourceStatus::Finished);
        (
            std::iter::from_fn(|| source.try_recv_change()).collect(),
            std::iter::from_fn(|| source.try_recv_presence()).collect(),
        )
    }

    fn play(&self, coordinator: &mut Coordinator, office: &mut Shared) -> Vec<Noticed> {
        let (changes, presences) = self.replay();
        let noticed = changes
            .iter()
            .map(|change| coordinator.notice(change))
            .collect();
        for presence in &presences {
            coordinator.arrive(presence, office);
        }
        noticed
    }
}

fn triaged(row: &str, at_ms: u64) -> Tape {
    Tape::new()
        .row(at_ms, row)
        .cell(at_ms + 400, row, "Status", "", "Triaged")
}

fn two_triaged() -> Tape {
    let mut tape = triaged("R-1", 1_000);
    tape.lines.extend(triaged("R-2", 2_000).lines);
    tape.sequence = 2;
    tape
}

fn filled(window: &str, at_ms: u64) -> Tape {
    Tape::new()
        .focus(at_ms, window, "Owner")
        .field(at_ms + 300, window, "Owner", "Mira Okafor")
        .field(at_ms + 600, window, "Queue", "Vendor review")
}

fn two_forms() -> Tape {
    let mut tape = filled("Request R-501", 1_000);
    tape.lines.extend(filled("Request R-502", 2_000).lines);
    tape
}

async fn offered(
    coordinator: &mut Coordinator,
    office: &mut Shared,
    now_ms: u64,
) -> Option<Offered> {
    let ready = coordinator.due(office, now_ms)?;
    let decided = Coordinator::decide(ready, None).await;
    let staged = coordinator.settle(decided, office, |_| now_ms)?;
    coordinator.present(staged, office, |_| now_ms)
}

fn tab(
    coordinator: &mut Coordinator,
    offer: Offered,
    office: &mut Shared,
    now_ms: u64,
) -> (Result<Executed<String>, Declined>, Trace) {
    let made = adapters(office);
    coordinator.accept(offer, office, |_| now_ms, made)
}

fn learner() -> Coordinator {
    Coordinator::new(Vec::new())
}

#[tokio::test]
async fn learned_trace_waits_for_new_presence_then_links_verified_file_move() {
    use carry_observation::capture::{
        AppIdentity, CaptureSession, Change as Captured, NativeEvent,
    };
    use carry_trace::{Collector, Fact, Presentation, ResultKind, Source, Stage};

    let collector = Collector::new(64);
    let mut stream = collector.subscribe();
    let mut coordinator = learner().with_trace(collector.producer());
    let mut office = office();
    office.front(FINDER);
    let finder = AppIdentity {
        pid: 7,
        bundle_id: Some("com.apple.finder".into()),
        name: FINDER.into(),
    };
    let mut capture = CaptureSession::new("learn-trace");
    let root = "/Users/fictional";
    let moved = |name| Captured::FileMoved {
        from: format!("{root}/{INBOX}/{name}"),
        to: format!("{root}/{FILED}/{name}"),
    };
    let picked = |name| Captured::FileSelected {
        app: finder.clone(),
        path: format!("{root}/{INBOX}/{name}"),
    };
    let recording = [
        Captured::AccessibilityPermission { granted: true },
        Captured::AppActivated {
            app: finder.clone(),
        },
        moved("Scan-01.pdf"),
        moved("Scan-02.pdf"),
        picked("Scan-02.pdf"),
        picked("Scan-03.pdf"),
    ]
    .into_iter()
    .enumerate()
    .map(|(index, change)| {
        let at = 1_000 + index as u64 * 100;
        let event = capture
            .ingest(
                NativeEvent {
                    observed_at_ms: at,
                    change,
                },
                at,
            )
            .unwrap();
        serde_json::to_string(&event).unwrap()
    })
    .collect::<Vec<_>>();
    let config = WatchConfig::new(RequestProfiles::default())
        .with_changes(ChangeConfig::new().with_file_root(root));
    let source =
        LiveSource::replay_observations(config, Cursor::new(recording.join("\n")), Duration::ZERO);
    assert_eq!(source.wait(DEADLINE), SourceStatus::Finished);
    let mut changes = std::iter::from_fn(|| source.try_recv_captured_change());
    assert_eq!(
        coordinator.notice_captured(&changes.next().unwrap()),
        Noticed::Recorded
    );
    assert_eq!(
        coordinator.notice_captured(&changes.next().unwrap()),
        Noticed::Recorded
    );
    assert!(
        !coordinator.arrive_captured(&source.try_recv_captured_presence().unwrap(), &mut office)
    );
    let before = stream.read();
    assert!(before.iter().all(|event| event.attempt_id.is_none()));
    let [first, repeated] = before.as_slice() else {
        panic!("two learned progress updates");
    };
    let (Fact::Watch { watch: first }, Fact::Watch { watch: repeated }) =
        (&first.fact, &repeated.fact)
    else {
        panic!("watch facts");
    };
    assert_eq!(first.source, Source::Learned);
    assert_eq!(first.key, repeated.key);
    assert_eq!(
        first
            .inputs
            .iter()
            .map(|input| input.seen)
            .collect::<Vec<_>>(),
        [true, false, false]
    );
    assert_eq!(
        repeated
            .inputs
            .iter()
            .map(|input| input.observation_id.as_deref())
            .collect::<Vec<_>>(),
        [Some("learn-trace:3"), Some("learn-trace:4"), None]
    );

    assert!(
        coordinator.arrive_captured(&source.try_recv_captured_presence().unwrap(), &mut office)
    );
    let offer = offered(&mut coordinator, &mut office, 1_600).await.unwrap();
    offer.presentation(Presentation::Shown);
    offer.presentation(Presentation::Tab);
    assert!(verified(
        &tab(&mut coordinator, offer, &mut office, 1_700)
            .0
            .unwrap()
            .applied
    ));

    let events = stream.read();
    let attempt = events[0].attempt_id.unwrap();
    assert_eq!(
        events[0].fact,
        Fact::Proposed {
            source: Source::Learned
        }
    );
    assert!(
        events
            .iter()
            .all(|event| event.attempt_id == Some(attempt) && event.cause.is_none())
    );
    let Fact::Inputs { key, inputs } = &events[1].fact else {
        panic!("linked inputs");
    };
    assert_eq!(*key, repeated.key);
    assert_eq!(inputs[2].observation_id.as_deref(), Some("learn-trace:6"));
    assert!(events.iter().any(|event| event.fact
        == Fact::Effect {
            index: 0,
            stage: Stage::ReadBack,
            result: ResultKind::Passed
        }));
    let serialized = serde_json::to_string(&events).unwrap();
    for private in ["Scan-", "Scans/", root] {
        assert!(!serialized.contains(private));
    }
}

#[test]
fn learned_watches_survive_an_attempt_until_reset_without_inventing_evidence_ids() {
    use carry_trace::{Collector, Fact};

    let collector = Collector::new(32);
    let mut trace = collector.subscribe();
    let mut coordinator = learner().with_trace(collector.producer());
    let mut office = office();
    office.focus("Request R-502");
    two_forms().play(&mut coordinator, &mut office);
    office.front(NUMBERS);
    two_triaged().play(&mut coordinator, &mut office);
    let mut active = std::collections::BTreeMap::new();
    for event in trace.read() {
        assert_eq!(event.attempt_id, None);
        match event.fact {
            Fact::Watch { watch } => {
                assert!(
                    watch
                        .inputs
                        .iter()
                        .all(|input| input.observation_id.is_none())
                );
                active.insert(watch.key, watch.title);
            }
            Fact::WatchCleared { key } => {
                active.remove(&key);
            }
            fact => panic!("unexpected fact before a match: {fact:?}"),
        }
    }
    let pending = active
        .into_iter()
        .map(|(key, title)| (title, key))
        .collect::<BTreeMap<_, _>>();
    assert_eq!(pending.len(), 2);

    Tape::new()
        .row(3_000, "R-3")
        .play(&mut coordinator, &mut office);
    let events = trace.read();
    assert!(events.iter().all(|event| event.attempt_id.is_some()));
    let Fact::Inputs { key, inputs } = &events[1].fact else {
        panic!("expected attempt inputs");
    };
    assert!(
        inputs
            .iter()
            .all(|input| input.seen && input.observation_id.is_none())
    );

    assert_eq!(key, &pending["Repeated table edit"]);

    coordinator.forget();
    let reset = trace.read();
    assert_eq!(reset.len(), 2);
    assert!(reset.iter().all(|event| event.attempt_id.is_none()));
    for key in pending.values() {
        assert!(
            reset
                .iter()
                .any(|event| event.fact == Fact::WatchCleared { key: key.clone() })
        );
    }
}

#[tokio::test]
async fn two_rows_by_hand_then_the_third_row_is_offered_once_and_tab_verifies() {
    let mut office = office();
    office.front(NUMBERS);
    let mut coordinator = learner();

    let noticed = two_triaged()
        .row(3_000, "R-3")
        .play(&mut coordinator, &mut office);

    assert_eq!(noticed, [Noticed::Recorded, Noticed::Recorded]);
    let offer = offered(&mut coordinator, &mut office, 3_100).await.unwrap();
    assert_eq!(offer.app(), NUMBERS);
    assert_eq!(offer.changes().len(), 1);
    let Target::Cells { row, values, .. } = &offer.changes()[0].target else {
        panic!("a cells change");
    };
    assert_eq!(
        (
            row.as_str(),
            values[0].column.as_str(),
            values[0].value.as_str()
        ),
        ("R-3", "Status", "Triaged")
    );
    assert_eq!(office.cell(REPAIRS, "R-3", "Status"), "");

    let (done, _) = tab(&mut coordinator, offer, &mut office, 3_500);
    assert!(verified(&done.unwrap().applied));
    assert_eq!(office.cell(REPAIRS, "R-3", "Status"), "Triaged");
    assert_eq!(office.cell(REPAIRS, "R-4", "Status"), "");
    assert!(
        offered(&mut coordinator, &mut office, 3_600)
            .await
            .is_none()
    );
}

#[tokio::test]
async fn a_selection_change_during_the_final_read_stops_a_learned_write_and_keeps_the_new_row() {
    let mut office = office();
    office.front(NUMBERS);
    let mut coordinator = learner();
    two_triaged()
        .row(3_000, "R-3")
        .play(&mut coordinator, &mut office);
    let offer = offered(&mut coordinator, &mut office, 3_100).await.unwrap();
    let (_, delayed) = Tape::new().row(2_900, "R-4").replay();
    coordinator.check_presence(&delayed[0]);
    assert!(coordinator.retirement(&offer, |_| 3_120).is_none());
    let desk = office.clone();
    let last_read = desk.reads() + 3;
    let made = adapters(&desk);
    let (_, queued) = Tape::new().row(3_501, "R-4").replay();
    let (result, _) = coordinator.accept(
        offer,
        &mut office,
        |coordinator| {
            if desk.reads() >= last_read {
                coordinator.check_presence(&queued[0]);
            }
            3_501
        },
        made,
    );
    assert!(office.log().is_empty());
    assert_eq!(office.cell(REPAIRS, "R-3", "Status"), "");
    assert_eq!(
        result.unwrap().applied,
        [Applied::Outcome(Outcome::ContextChanged)]
    );
    assert!(coordinator.arrive(&queued[0], &mut office));
    let next = offered(&mut coordinator, &mut office, 3_600).await.unwrap();
    assert!(matches!(&next.changes()[0].target, Target::Cells { row, .. } if row == "R-4"));
    let (_, tied) = Tape::new().row(3_501, "R-3").replay();
    coordinator.check_presence(&tied[0]);
    assert!(matches!(
        coordinator.retirement(&next, |_| 3_610),
        Some(OfferExit::Superseded)
    ));
}

#[tokio::test]
async fn two_forms_by_hand_then_the_third_window_is_offered_once_and_tab_verifies() {
    let mut office = office();
    office.focus("Request R-502");
    let mut coordinator = learner();

    let noticed = two_forms().play(&mut coordinator, &mut office);
    assert_eq!(noticed, [Noticed::Recorded; 4]);
    assert_eq!(coordinator.waiting(), None);

    office.focus("Request R-503");
    let landed = Tape::new()
        .focus(3_000, "Request R-503", "Owner")
        .play(&mut coordinator, &mut office);
    assert!(landed.is_empty());
    let offer = offered(&mut coordinator, &mut office, 3_100).await.unwrap();
    let Target::Text { fields } = &offer.changes()[0].target else {
        panic!("a text change");
    };
    let filled: Vec<_> = fields
        .iter()
        .map(|field| (field.label.as_str(), field.value.as_str()))
        .collect();
    assert_eq!(
        filled,
        [("Owner", "Mira Okafor"), ("Queue", "Vendor review")]
    );

    let (done, _) = tab(&mut coordinator, offer, &mut office, 3_500);
    assert!(verified(&done.unwrap().applied));
    assert_eq!(office.field("Request R-503", "Owner"), "Mira Okafor");
    assert_eq!(office.field("Request R-503", "Queue"), "Vendor review");
    assert_eq!(office.field("Request R-503", "Note"), "Fictional");
    assert_eq!(office.field("Request R-501", "Owner"), "");
}

#[tokio::test]
async fn two_moves_by_hand_then_the_selected_third_file_is_offered_and_tab_moves_it() {
    let mut office = office();
    office.front(FINDER);
    let mut coordinator = learner();

    Tape::new()
        .moved(1_000, "Scan-01.pdf")
        .moved(2_000, "Scan-02.pdf")
        .picked(3_000, "Scan-03.pdf")
        .play(&mut coordinator, &mut office);

    let offer = offered(&mut coordinator, &mut office, 3_100).await.unwrap();
    assert_eq!(
        offer.changes()[0].target,
        Target::File {
            name: "Scan-03.pdf".into(),
            from: INBOX.into(),
            to: FILED.into(),
        }
    );
    let (done, _) = tab(&mut coordinator, offer, &mut office, 3_500);
    assert!(verified(&done.unwrap().applied));
    assert_eq!(office.files(INBOX), ["Scan-04.pdf"]);
    assert!(office.files(FILED).contains(&"Scan-03.pdf".to_owned()));
}

#[tokio::test]
async fn carrys_own_tab_write_is_not_a_third_example_and_offers_nothing_by_itself() {
    let mut office = office();
    office.front(NUMBERS);
    let mut coordinator = learner();
    two_triaged()
        .row(3_000, "R-3")
        .play(&mut coordinator, &mut office);
    let offer = offered(&mut coordinator, &mut office, 3_100).await.unwrap();
    tab(&mut coordinator, offer, &mut office, 3_500).0.unwrap();

    let noticed = Tape::new()
        .cell(9_000, "R-3", "Status", "", "Triaged")
        .play(&mut coordinator, &mut office);

    assert_eq!(noticed, [Noticed::Own]);
    assert_eq!(coordinator.history().len(), 2);
    assert_eq!(coordinator.waiting(), None);
    assert!(
        offered(&mut coordinator, &mut office, 9_100)
            .await
            .is_none()
    );
    assert_eq!(office.log(), ["write Repairs"]);
}

#[tokio::test]
async fn only_the_matching_echo_inside_its_window_is_dropped() {
    let mut office = office();
    office.front(NUMBERS);
    let mut coordinator = learner();
    two_triaged()
        .row(3_000, "R-3")
        .play(&mut coordinator, &mut office);
    let offer = offered(&mut coordinator, &mut office, 3_100).await.unwrap();
    tab(&mut coordinator, offer, &mut office, 3_500).0.unwrap();

    let noticed = Tape::new()
        .cell(4_000, "R-4", "Status", "", "Triaged")
        .cell(4_100, "R-3", "Status", "", "Waiting")
        .cell(70_000, "R-3", "Status", "", "Triaged")
        .play(&mut coordinator, &mut office);

    assert_eq!(noticed, [Noticed::Recorded; 3]);
    assert_eq!(coordinator.history().len(), 5);
}

#[tokio::test]
async fn disagreeing_examples_stay_quiet() {
    let mut office = office();
    office.front(NUMBERS);
    let mut coordinator = learner();

    Tape::new()
        .cell(1_000, "R-1", "Status", "", "Triaged")
        .cell(2_000, "R-2", "Status", "", "Waiting")
        .row(3_000, "R-3")
        .play(&mut coordinator, &mut office);

    assert!(
        offered(&mut coordinator, &mut office, 3_100)
            .await
            .is_none()
    );
    assert!(office.log().is_empty());
}

#[tokio::test]
async fn one_example_stays_quiet_without_reading_the_desk() {
    let mut office = office();
    office.front(NUMBERS);
    let mut coordinator = learner();

    triaged("R-1", 1_000)
        .row(3_000, "R-3")
        .play(&mut coordinator, &mut office);

    assert_eq!(coordinator.waiting(), None);
    assert!(
        offered(&mut coordinator, &mut office, 3_100)
            .await
            .is_none()
    );
    assert_eq!(office.reads(), 0);
}

#[tokio::test]
async fn an_item_already_filled_stays_quiet() {
    let mut office = office();
    office.front(NUMBERS);
    office.set("R-3", "Status", "Triaged");
    let mut coordinator = learner();

    two_triaged()
        .row(3_000, "R-3")
        .play(&mut coordinator, &mut office);

    assert!(
        offered(&mut coordinator, &mut office, 3_100)
            .await
            .is_none()
    );
    assert!(office.log().is_empty());
}

#[tokio::test]
async fn a_new_capture_session_forgets_the_examples() {
    let mut office = office();
    office.front(NUMBERS);
    let mut coordinator = learner();
    two_triaged().play(&mut coordinator, &mut office);
    assert_eq!(coordinator.history().len(), 2);

    Tape::in_session("bench-live-2")
        .row(3_000, "R-3")
        .play(&mut coordinator, &mut office);

    assert!(coordinator.history().is_empty());
    assert!(
        offered(&mut coordinator, &mut office, 3_100)
            .await
            .is_none()
    );
}

#[tokio::test]
async fn leaving_the_landed_form_for_another_window_drops_its_offer() {
    let mut office = office();
    office.focus("Request R-502");
    let mut coordinator = learner();
    two_forms().play(&mut coordinator, &mut office);
    office.focus("Request R-503");
    Tape::new()
        .focus(3_000, "Request R-503", "Owner")
        .play(&mut coordinator, &mut office);
    assert_eq!(coordinator.waiting(), Some(INTAKE));

    office.focus("Notes");
    Tape::new()
        .focus(3_200, "Notes", "Body")
        .play(&mut coordinator, &mut office);

    assert_eq!(coordinator.waiting(), None);
    assert!(
        offered(&mut coordinator, &mut office, 3_300)
            .await
            .is_none()
    );
    assert_eq!(office.field("Notes", "Body"), "");
}

#[tokio::test]
async fn a_form_offer_read_in_one_window_writes_nothing_after_a_switch() {
    let mut office = office();
    office.focus("Request R-502");
    let mut coordinator = learner();
    two_forms().play(&mut coordinator, &mut office);
    office.focus("Request R-503");
    Tape::new()
        .focus(3_000, "Request R-503", "Owner")
        .play(&mut coordinator, &mut office);
    let offer = offered(&mut coordinator, &mut office, 3_100).await.unwrap();

    office.focus("Request R-501");
    Tape::new()
        .focus(3_200, "Request R-501", "Owner")
        .play(&mut coordinator, &mut office);
    let (result, trace) = tab(&mut coordinator, offer, &mut office, 3_300);

    assert_eq!(result.err(), Some(Declined::Changed));
    drop(trace);
    assert!(office.log().is_empty());
    assert_eq!(office.field("Request R-501", "Owner"), "");
}

#[tokio::test]
async fn edits_that_cannot_name_their_item_are_rejected() {
    let mut office = office();
    let mut coordinator = learner();

    let noticed = Tape::new()
        .change(
            1_000,
            INTAKE,
            None,
            Edit::Field {
                label: Some("Owner".into()),
                role: None,
                before: String::new(),
                after: "Mira Okafor".into(),
            },
        )
        .change(
            1_100,
            INTAKE,
            Some("Request R-501"),
            Edit::Field {
                label: None,
                role: None,
                before: String::new(),
                after: "Mira Okafor".into(),
            },
        )
        .change(
            1_200,
            FINDER,
            None,
            Edit::FileMove {
                name: "Scan-05.pdf".into(),
                from_folder: INBOX.into(),
                to_folder: INBOX.into(),
            },
        )
        .play(&mut coordinator, &mut office);

    assert_eq!(noticed, [Noticed::Rejected; 3]);
    assert!(coordinator.history().is_empty());
}

#[tokio::test]
async fn escape_on_a_learned_offer_writes_nothing() {
    let mut office = office();
    office.front(NUMBERS);
    let mut coordinator = learner();
    two_triaged()
        .row(3_000, "R-3")
        .play(&mut coordinator, &mut office);

    let offer = offered(&mut coordinator, &mut office, 3_100).await.unwrap();
    coordinator.end(offer, OfferExit::Dismissed);

    Tape::new()
        .row(3_500, "R-3")
        .play(&mut coordinator, &mut office);
    assert!(
        offered(&mut coordinator, &mut office, 3_600)
            .await
            .is_none()
    );
    assert_eq!(office.cell(REPAIRS, "R-3", "Status"), "");
    assert!(office.log().is_empty());
}

fn handoff(item: &str) -> Vec<Trigger> {
    let lines = [
        ("Numbers", 10_000),
        ("Finder", 10_300),
    ]
    .iter()
    .enumerate()
    .map(|(index, (app, at_ms))| {
        let name = format!("{}.request_id", app.to_lowercase());
        let value = item;
        json!({
            "event": {"schema_version": 1, "session_id": SESSION, "sequence": index + 1,
                "event_id": format!("handoff-{index}"), "observed_at_ms": at_ms},
            "signals": [{"name": name, "value": value,
                "source_app": {"pid": 40, "bundle_id": format!("com.example.{}", app.to_lowercase()), "name": app},
                "observation_id": format!("handoff-{index}"), "observed_at_ms": at_ms}],
        })
        .to_string()
    })
    .collect::<Vec<_>>()
    .join("\n");
    let config = WatchConfig::new(RequestProfiles::default())
        .with_workflow(Workflow::from_json(NUMBERS_FINDER).unwrap());
    let source =
        LiveSource::replay_signals(config, Cursor::new(lines.into_bytes()), Duration::ZERO);
    source.wait(DEADLINE);
    std::iter::from_fn(|| source.try_recv()).collect()
}

#[tokio::test]
async fn workflow_triggers_and_learned_routines_share_one_coordinator() {
    let mut office = office();
    let template = RoutineTemplate::from_json(NUMBERS_FINDER_ROUTINE.as_bytes()).unwrap();
    let mut coordinator = Coordinator::new(vec![template]);

    two_triaged()
        .row(3_000, "R-3")
        .play(&mut coordinator, &mut office);
    office.front(NUMBERS);
    let learned = offered(&mut coordinator, &mut office, 3_100).await.unwrap();
    tab(&mut coordinator, learned, &mut office, 3_200)
        .0
        .unwrap();

    let triggers = handoff("P-301");
    assert_eq!(triggers.len(), 1);
    assert!(coordinator.observe(triggers[0].clone()));
    Tape::new()
        .row(10_200, "R-4")
        .play(&mut coordinator, &mut office);
    let workflow = offered(&mut coordinator, &mut office, 10_400)
        .await
        .unwrap();
    let kinds: Vec<_> = workflow
        .changes()
        .iter()
        .map(|change| change.target.kind())
        .collect();
    assert_eq!(kinds, ["cells", "file"]);
    tab(&mut coordinator, workflow, &mut office, 10_500)
        .0
        .unwrap();

    assert_eq!(office.cell(REPAIRS, "R-3", "Status"), "Triaged");
    assert_eq!(
        office.cell("Purchase requests", "P-301", "Queue"),
        "Vendor review"
    );
    assert_eq!(office.files("Vendor review"), ["P-301.txt"]);
    assert_eq!(coordinator.history().len(), 2);
}

#[tokio::test]
async fn a_delayed_selection_during_a_correction_preserves_the_change_and_its_companion() {
    use carry_agent::request::{Focus, Request};

    let mut office = office();
    office.front(NUMBERS);
    let template = RoutineTemplate::from_json(NUMBERS_FINDER_ROUTINE.as_bytes()).unwrap();
    let mut coordinator = Coordinator::new(vec![template]);
    two_triaged().play(&mut coordinator, &mut office);
    assert!(coordinator.observe(handoff("P-301").remove(0)));
    let original = offered(&mut coordinator, &mut office, 10_400)
        .await
        .unwrap();
    assert!(coordinator.request(Request {
        transcript: "No, purchasing.".into(),
        focus: Focus::Suggestion {
            changes: original.changes().to_vec()
        },
        session_id: "speech".into(),
        at_ms: 10_500,
    }));
    let ready = coordinator.due(&mut office, 10_510).unwrap();
    let decided = Coordinator::decide(ready, None).await;
    Tape::new()
        .row(10_450, "R-3")
        .play(&mut coordinator, &mut office);
    let staged = coordinator
        .settle(decided, &mut office, |_| 10_520)
        .unwrap();
    coordinator.end(original, OfferExit::Dismissed);
    let corrected = coordinator
        .present(staged, &mut office, |_| 10_530)
        .unwrap();
    assert!(corrected.explicit());
    assert!(office.log().is_empty());
    let (done, _) = tab(&mut coordinator, corrected, &mut office, 10_550);
    assert!(verified(&done.unwrap().applied));
    assert_eq!(
        office.cell("Purchase requests", "P-301", "Queue"),
        "Purchasing"
    );
    assert_eq!(office.files("Purchasing"), ["P-301.txt"]);
    assert_eq!(office.cell(REPAIRS, "R-3", "Status"), "");
}

#[test]
fn learning_is_a_live_config_switch_and_makes_workflows_optional() {
    let dir = tempfile::tempdir().unwrap();
    let learning = dir.path().join("learn.json");
    std::fs::write(&learning, json!({"learn": true}).to_string()).unwrap();
    let config = LiveConfig::load(&learning).unwrap();
    assert!(config.learns());
    assert!(config.workflow_ids().is_empty());

    let bundled =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../desktop/live/learn.json");
    let config = LiveConfig::load(&bundled).unwrap();
    assert!(config.learns());
    assert_eq!(
        config.workflow_ids(),
        ["numbers-to-finder", "finder-to-numbers"]
    );

    let purchase =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../desktop/live/purchase.json");
    assert!(!LiveConfig::load(&purchase).unwrap().learns());

    let empty = dir.path().join("empty.json");
    std::fs::write(&empty, json!({"workflows": []}).to_string()).unwrap();
    assert!(LiveConfig::load(&empty).is_err());
}
