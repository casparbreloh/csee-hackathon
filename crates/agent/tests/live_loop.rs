#[path = "support/adapter.rs"]
mod adapter;

use adapter::Spoken;
use axum::{Json, Router, http::StatusCode, routing::post};
use carry_agent::{
    Adapter, Applied, Change, Executed, Langfuse, Matcher, OfferExit, OpenAI, Outcome, Target,
    Trace,
    live::{Coordinator, Decided, Declined, Desk, LiveConfig, Offered, RoutineTemplate, Staged},
    table::{Edit, Sheet, Table},
    text::{Form, Slot, Text},
};
use carry_observation::{
    event_workflow::{NamedSignal, SignalValue, Workflow},
    live_source::{LiveSource, Trigger, WatchConfig},
    request_profiles::RequestProfiles,
};
use rig_core::providers::openai::OpenAIConfig;
use rig_http::test_utils::RecordingHttpClient;
use serde_json::{Value, json};
use std::{
    cell::RefCell,
    collections::BTreeMap,
    io::Cursor,
    rc::Rc,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::net::TcpListener;

const MAIL_NUMBERS: &str = include_str!("../../observation/workflows/mail-numbers.json");
const NUMBERS_FINDER: &str = include_str!("../../observation/workflows/numbers-finder.json");
const FINDER_NUMBERS: &str = include_str!("../../observation/workflows/finder-numbers.json");
const MAIL_NUMBERS_ROUTINE: &str =
    include_str!("../../observation/workflows/mail-numbers.routine.json");
const NUMBERS_FINDER_ROUTINE: &str =
    include_str!("../../observation/workflows/numbers-finder.routine.json");
const FINDER_NUMBERS_ROUTINE: &str =
    include_str!("../../observation/workflows/finder-numbers.routine.json");
const HANDOFF: &str =
    include_str!("../../observation/tests/fixtures/purchase/live-loop-handoff.ndjson");
const INTAKE: &str = "Carry Observation Intake";
const TABLE: &str = "Purchase requests";
const SESSION: &str = "desk-session-7";

type ReadEvent = fn(&mut Office);

#[derive(Default)]
struct Office {
    front: String,
    tables: BTreeMap<String, Vec<Vec<String>>>,
    fields: Vec<(String, String)>,
    folders: BTreeMap<String, Vec<String>>,
    log: Vec<String>,
    reads: usize,
    unreadable: bool,
    now_ms: u64,
    on_read: Option<(usize, ReadEvent)>,
    queued: Option<Trigger>,
}

#[derive(Clone)]
struct Shared(Rc<RefCell<Office>>);

impl Shared {
    fn during_read(&self, number: usize, event: ReadEvent) {
        self.0.borrow_mut().on_read = Some((number, event));
    }

    fn sync(&self, coordinator: &mut Coordinator) -> u64 {
        let mut office = self.0.borrow_mut();
        if let Some(trigger) = office.queued.take() {
            coordinator.observe(trigger);
        }
        office.now_ms
    }

    fn front(&self, app: &str) {
        self.0.borrow_mut().front = app.into();
    }

    fn cell(&self, row: &str, column: &str) -> String {
        let office = self.0.borrow();
        let grid = &office.tables[TABLE];
        let at = grid[0].iter().position(|name| name == column).unwrap();
        grid.iter().find(|cells| cells[0] == row).unwrap()[at].clone()
    }

    fn set(&self, row: &str, column: &str, value: &str) {
        let mut office = self.0.borrow_mut();
        let grid = office.tables.get_mut(TABLE).unwrap();
        let at = grid[0].iter().position(|name| name == column).unwrap();
        grid.iter_mut().find(|cells| cells[0] == row).unwrap()[at] = value.into();
    }

    fn log(&self) -> Vec<String> {
        self.0.borrow().log.clone()
    }

    fn files(&self, folder: &str) -> Vec<String> {
        self.0.borrow().folders[folder].clone()
    }
}

fn office() -> Shared {
    let rows = [
        ["Request", "Supplier", "Category", "Queue"],
        ["P-100", "Atlas Paper", "New vendor", "Vendor review"],
        ["P-101", "Studio West", "Renewal", "Purchasing"],
        ["P-103", "Beacon Labs", "New vendor", "Vendor review"],
        ["P-301", "Harbor Ink", "New vendor", ""],
        ["P-302", "Juniper Desks", "Renewal", ""],
        ["P-303", "Kestrel Lamps", "New vendor", ""],
    ];
    let grid = rows
        .iter()
        .map(|row| row.iter().map(|cell| (*cell).to_owned()).collect())
        .collect();
    let mut office = Office::default();
    office.tables.insert(TABLE.into(), grid);
    office.folders.insert(
        INTAKE.into(),
        vec!["P-301.txt".into(), "P-302.txt".into(), "P-303.txt".into()],
    );
    office.folders.insert("Vendor review".into(), Vec::new());
    office.folders.insert("Purchasing".into(), Vec::new());
    Shared(Rc::new(RefCell::new(office)))
}

impl Desk for Shared {
    type Error = String;

    fn frontmost(&mut self, app: &str) -> bool {
        self.0.borrow().front == app
    }

    fn table(&mut self, _app: &str, table: &str) -> Result<Vec<Vec<String>>, String> {
        let mut office = self.0.borrow_mut();
        office.reads += 1;
        if let Some((number, event)) = office.on_read
            && office.reads == number
        {
            event(&mut office);
        }
        if office.unreadable {
            return Err("unreadable".into());
        }
        office
            .tables
            .get(table)
            .cloned()
            .ok_or_else(|| format!("no table {table}"))
    }

    fn fields(&mut self, _app: &str) -> Result<Vec<Slot>, String> {
        Ok(self
            .0
            .borrow()
            .fields
            .iter()
            .map(|(label, value)| Slot {
                label: label.clone(),
                value: value.clone(),
                secure: false,
            })
            .collect())
    }

    fn folder(&mut self, _app: &str, folder: &str) -> Result<Vec<String>, String> {
        self.0
            .borrow()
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
        Desk::table(&mut self.0, "Numbers", table)
    }

    fn write(&mut self, table: &str, edits: &[Edit]) -> Result<bool, String> {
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
        Desk::fields(&mut self.0, "Forms")
    }

    fn write(&mut self, label: &str, value: &str) -> Result<(), String> {
        let mut office = self.0.0.borrow_mut();
        let field = office
            .fields
            .iter_mut()
            .find(|(name, _)| name == label)
            .ok_or("no field")?;
        field.1 = value.into();
        office.log.push(format!("fill {label}"));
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
        office
            .0
            .borrow_mut()
            .log
            .push(format!("adapter {}", change.target.kind()));
        Ok(match change.target {
            Target::Cells { .. } => Box::new(Spoken(Table::new(Grid(office.clone())))),
            Target::Text { .. } => Box::new(Spoken(Text::new(Fields(office.clone())))),
            Target::File { .. } => Box::new(Folders(office.clone())),
        })
    }
}

fn signal(name: &str, value: &str, app: &str, observation: &str, ms: u64) -> Value {
    json!({
        "name": name,
        "value": value,
        "source_app": {"pid": 40, "bundle_id": format!("com.example.{}", app.to_lowercase()), "name": app},
        "observation_id": observation,
        "observed_at_ms": ms,
    })
}

struct Stream {
    session: String,
    lines: String,
    sequence: u64,
}

impl Stream {
    fn new() -> Self {
        Self::in_session(SESSION)
    }

    fn in_session(session: &str) -> Self {
        Self {
            session: session.into(),
            lines: String::new(),
            sequence: 0,
        }
    }

    fn select(mut self, at_ms: u64, app: &str, value: &str) -> Self {
        self.sequence += 1;
        let event = format!("pick-{}-{}", app.to_lowercase(), self.sequence);
        let name = format!("{}.request_id", app.to_lowercase());
        let value = value.trim_end_matches(".txt");
        let frame = json!({
            "event": {"schema_version": 1, "session_id": self.session, "sequence": self.sequence,
                "event_id": event, "observed_at_ms": at_ms},
            "signals": [signal(&name, value, app, &event, at_ms)],
        });
        self.lines.push_str(&frame.to_string());
        self.lines.push('\n');
        self
    }

    fn triggers(self, workflows: &[&str]) -> Vec<Trigger> {
        self.triggers_with(workflows, WatchConfig::new(RequestProfiles::default()))
    }

    fn triggers_with(self, workflows: &[&str], config: WatchConfig) -> Vec<Trigger> {
        let source = self.source(workflows, config);
        source.wait(Duration::from_secs(5));
        std::iter::from_fn(|| source.try_recv()).collect()
    }

    fn source(self, workflows: &[&str], config: WatchConfig) -> LiveSource {
        let config = workflows.iter().fold(config, |config, json| {
            config.with_workflow(Workflow::from_json(json).unwrap())
        });
        LiveSource::replay_signals(config, Cursor::new(self.lines.into_bytes()), Duration::ZERO)
    }
}

fn templates() -> Vec<RoutineTemplate> {
    [
        MAIL_NUMBERS_ROUTINE,
        NUMBERS_FINDER_ROUTINE,
        FINDER_NUMBERS_ROUTINE,
    ]
    .map(|json| RoutineTemplate::from_json(json.as_bytes()).unwrap())
    .into()
}

const ALL: [&str; 3] = [MAIL_NUMBERS, NUMBERS_FINDER, FINDER_NUMBERS];

async fn offered(
    coordinator: &mut Coordinator,
    office: &mut Shared,
    now_ms: u64,
) -> Option<Offered> {
    let ready = coordinator.due(office, now_ms)?;
    let decided = Coordinator::decide(ready, None).await;
    settle(coordinator, decided, office, now_ms)
}

fn settle(
    coordinator: &mut Coordinator,
    decided: Decided,
    office: &mut Shared,
    now_ms: u64,
) -> Option<Offered> {
    office.0.borrow_mut().now_ms = now_ms;
    let desk = office.clone();
    let sync = |coordinator: &mut Coordinator| desk.sync(coordinator);
    let staged = coordinator.settle(decided, office, sync)?;
    coordinator.present(staged, office, sync)
}

fn tab(
    coordinator: &mut Coordinator,
    offer: Offered,
    office: &mut Shared,
) -> (Result<Executed<String>, Declined>, Trace) {
    let made = adapters(office);
    let desk = office.clone();
    coordinator.accept(offer, office, |coordinator| desk.sync(coordinator), made)
}

fn completion(answer: Value) -> Value {
    json!({
        "id": "resp_test", "model": "test-model", "status": "completed",
        "output": [{"type": "message", "id": "msg_test", "role": "assistant", "status": "completed",
            "content": [{"type": "output_text", "text": answer.to_string(), "annotations": []}]}]
    })
}

fn verified(applied: &[Applied<String>]) -> bool {
    !applied.is_empty()
        && applied
            .iter()
            .all(|step| matches!(step, Applied::Outcome(Outcome::Verified)))
}

fn mail_then_numbers(item: &str) -> Stream {
    Stream::new()
        .select(1_000, "Mail", item)
        .select(1_400, "Numbers", item)
}

fn numbers_then_finder(item: &str) -> Stream {
    Stream::new()
        .select(1_000, "Numbers", item)
        .select(1_300, "Finder", "P-399.txt")
        .select(1_600, "Finder", &format!("{item}.txt"))
}

async fn traced_numbers_finder(
    action: carry_trace::Presentation,
    stale: bool,
) -> (Shared, Vec<carry_trace::Event>) {
    use carry_trace::{Collector, Event, Fact, Presentation, Reason, Source};

    let collector = Collector::new(128);
    let mut stream = collector.subscribe();
    let mut office = office();
    let mut coordinator = Coordinator::new(templates());
    let config = WatchConfig::new(RequestProfiles::default()).with_trace(collector.producer());
    let trigger = numbers_then_finder("P-302")
        .triggers_with(&ALL, config)
        .remove(0);
    let mut events: Vec<_> = stream
        .read()
        .into_iter()
        .filter(|event| event.attempt_id.is_some())
        .collect();
    assert!(
        matches!(events.as_slice(), [Event { fact: Fact::Matched { workflow }, .. }, Event { fact: Fact::Inputs { .. }, .. }] if workflow == "numbers-to-finder")
    );
    assert_eq!(
        events[0].cause.as_ref().unwrap().observation_id,
        "pick-finder-3"
    );
    assert_eq!(
        events[0].cause.as_ref().unwrap().evidence_event_ids,
        ["pick-numbers-1", "pick-finder-3"]
    );
    let attempt = events[0].attempt_id;
    assert!(attempt.is_some());
    coordinator.observe(trigger);
    office.front("Finder");
    let ready = coordinator.due(&mut office, 1_700).unwrap();
    let mut checkpoints = Vec::new();
    let decision = Coordinator::decide_recording(ready, None, |checkpoint| {
        checkpoints.push(serde_json::to_value(checkpoint).unwrap());
    })
    .await;
    assert!(
        coordinator
            .settle(decision, &mut office, |_| 1_700)
            .is_none()
    );
    assert_eq!(checkpoints.len(), 1);
    assert_eq!(checkpoints[0]["attempt_id"], json!(attempt));
    assert_eq!(checkpoints[0]["matcher"], "identity");
    assert_eq!(checkpoints[0]["outcome"]["kind"], "offer");
    assert_eq!(
        checkpoints[0]["outcome"]["changes"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert!(checkpoints[0]["context"].is_object());
    let held = stream.read();
    for fact in [
        Fact::Proposed {
            source: Source::Workflow,
        },
        Fact::Held {
            reason: Reason::AwaitingFocus,
        },
    ] {
        assert!(held.iter().any(|event| event.fact == fact));
    }
    events.extend(held);
    office.front("Numbers");
    let offer = offered(&mut coordinator, &mut office, 2_000).await.unwrap();
    let ready = stream.read();
    assert!(
        ready.iter().any(
            |event| matches!(&event.fact, Fact::Ready { app, effects: 2 } if app == "Numbers")
        )
    );
    assert!(
        !ready
            .iter()
            .any(|event| matches!(event.fact, Fact::Presentation { .. }))
    );
    events.extend(ready);

    offer.presentation(Presentation::Shown);
    if stale {
        office.set("P-302", "Queue", "Manually changed");
    }
    offer.presentation(action);
    match action {
        Presentation::Tab => {
            let trace_id = offer.trace_id().to_owned();
            let (done, _) = tab(&mut coordinator, offer, &mut office);
            if stale {
                assert!(matches!(done, Err(Declined::Changed)));
            } else {
                assert!(verified(&done.unwrap().applied));
            }
            events.extend(stream.read());
            assert!(
                events
                    .iter()
                    .any(|event| event.agent_trace_id.as_deref() == Some(&trace_id))
            );
        }
        Presentation::Esc => {
            coordinator.end(offer, OfferExit::Dismissed);
            events.extend(stream.read());
        }
        _ => unreachable!(),
    }
    assert!(events.iter().all(|event| event.attempt_id == attempt));
    let run = collector.subscribe().read();
    assert!(
        !run.iter()
            .any(|event| matches!(event.fact, Fact::Gap { .. }))
    );
    assert!(
        run.windows(2)
            .all(|pair| pair[0].sequence + 1 == pair[1].sequence)
    );
    assert_eq!(
        events
            .iter()
            .filter_map(|event| match event.fact {
                Fact::Presentation { action } => Some(action),
                _ => None,
            })
            .collect::<Vec<_>>(),
        [Presentation::Shown, action]
    );
    (office, events)
}

fn attempt_lifecycle(collector: &carry_trace::Collector) -> Vec<carry_trace::Event> {
    collector
        .subscribe()
        .read()
        .into_iter()
        .filter(|event| {
            event.attempt_id.is_some() && !matches!(event.fact, carry_trace::Fact::Inputs { .. })
        })
        .collect()
}

#[test]
fn traced_match_survives_expiry_before_agent_dequeues_it() {
    use carry_trace::{Collector, Fact, Reason};

    let collector = Collector::new(16);
    let config = WatchConfig::new(RequestProfiles::default()).with_trace(collector.producer());
    let triggers = numbers_then_finder("P-302")
        .select(100_000, "Finder", "P-399.txt")
        .triggers_with(&[NUMBERS_FINDER], config);
    assert!(triggers.is_empty());

    let events = attempt_lifecycle(&collector);
    assert!(matches!(events[0].fact, Fact::Matched { .. }));
    assert_eq!(
        events[1].fact,
        Fact::Dropped {
            reason: Reason::Expired
        }
    );
    assert_eq!(events[1].attempt_id, events[0].attempt_id);
}

#[test]
fn traced_resume_discards_only_attempts_from_the_previous_capture_epoch() {
    use carry_trace::{Collector, Fact, Reason};
    use std::sync::mpsc;

    let collector = Collector::new(16);
    let (wake, queued) = mpsc::channel();
    let (resume, gate) = mpsc::channel();
    let gate = Mutex::new(Some(gate));
    let config = WatchConfig::new(RequestProfiles::default())
        .with_trace(collector.producer())
        .on_trigger(move || {
            if let Some(gate) = gate.lock().unwrap().take() {
                wake.send(()).unwrap();
                gate.recv_timeout(Duration::from_secs(2)).unwrap();
            }
        });
    let source = numbers_then_finder("P-302")
        .select(2_000, "Numbers", "P-303")
        .select(2_300, "Finder", "P-303.txt")
        .source(&[NUMBERS_FINDER], config);
    queued.recv_timeout(Duration::from_secs(2)).unwrap();
    source.pause();
    source.resume();
    resume.send(()).unwrap();
    source.wait(Duration::from_secs(2));

    assert_eq!(source.try_recv().unwrap().candidate.request_id, "P-303");
    assert!(source.try_recv().is_none());
    let events = attempt_lifecycle(&collector);
    assert!(matches!(events[0].fact, Fact::Matched { .. }));
    assert!(matches!(events[1].fact, Fact::Matched { .. }));
    assert_eq!(
        events[2].fact,
        Fact::Dropped {
            reason: Reason::Interrupted
        }
    );
    assert_eq!(events[2].attempt_id, events[0].attempt_id);
    assert_ne!(events[2].attempt_id, events[1].attempt_id);
}

#[test]
fn traced_shutdown_reports_the_worker_failure_and_abandoned_attempt() {
    use carry_observation::live_source::SourceStatus;
    use carry_trace::{Collector, Fact, Reason};

    let collector = Collector::new(8);
    let (wake, queued) = std::sync::mpsc::channel();
    let config = WatchConfig::new(RequestProfiles::default())
        .with_trace(collector.producer())
        .on_trigger(move || {
            wake.send(()).unwrap();
            panic!("fictional capture worker failed");
        });
    let mut source = numbers_then_finder("P-302").source(&[NUMBERS_FINDER], config);
    queued.recv_timeout(Duration::from_secs(2)).unwrap();
    source.stop();

    assert!(matches!(source.status(), SourceStatus::Failed(_)));
    assert!(source.try_recv().is_none());
    let events = attempt_lifecycle(&collector);
    assert!(matches!(events[0].fact, Fact::Matched { .. }));
    assert_eq!(
        events[1].fact,
        Fact::Dropped {
            reason: Reason::Interrupted
        }
    );
    assert_eq!(events[0].attempt_id, events[1].attempt_id);
}

#[tokio::test]
async fn traced_tab_verifies_both_effects() {
    use carry_trace::{Fact, Presentation, ResultKind, Stage};

    let (office, events) = traced_numbers_finder(Presentation::Tab, false).await;
    assert_eq!(office.cell("P-302", "Queue"), "Purchasing");
    assert_eq!(office.files("Purchasing"), ["P-302.txt"]);
    assert_eq!(
        events.last().unwrap().fact,
        Fact::ExecutionFinished { verified: true }
    );
    for index in 0..2 {
        for stage in [Stage::Precheck, Stage::Write, Stage::ReadBack] {
            assert!(events.iter().any(|event| event.fact
                == Fact::Effect {
                    index,
                    stage,
                    result: ResultKind::Passed
                }));
        }
    }
}

struct InvoiceDesk {
    office: Shared,
    coordinator: Coordinator,
}

impl InvoiceDesk {
    fn new() -> Self {
        let fixture =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../e2e/fixtures/invoice");
        let (_, coordinator) = LiveConfig::load(&fixture.join("corrected-live.json"))
            .unwrap()
            .into_parts();
        let csv = std::fs::read_to_string(fixture.join("Carry Invoice Orders.csv")).unwrap();
        let office = office();
        {
            let mut desk = office.0.borrow_mut();
            desk.tables.insert(
                "Invoice orders".into(),
                csv.lines()
                    .map(|line| line.split(',').map(str::to_owned).collect())
                    .collect(),
            );
            desk.folders
                .insert("Intake".into(), vec!["PO-042.txt".into()]);
            desk.folders
                .insert("Receiving review".into(), vec!["PO-041.txt".into()]);
            desk.folders.insert("Ready for review".into(), Vec::new());
        }
        let desk = Self {
            office,
            coordinator,
        };
        desk.update("8", "Yes");
        desk.office
            .0
            .borrow_mut()
            .tables
            .get_mut("Invoice orders")
            .unwrap()[3][4] = "Receiving review".into();
        desk
    }

    fn update(&self, received: &str, checked: &str) {
        let mut desk = self.office.0.borrow_mut();
        let row = &mut desk.tables.get_mut("Invoice orders").unwrap()[3];
        row[2] = received.into();
        row[3] = checked.into();
    }

    async fn offer_on_return(&mut self, time: u64) -> Option<Offered> {
        let trigger = Stream::new()
            .select(time, "Numbers", "PO-041")
            .select(time + 200, "Finder", "PO-041.txt")
            .triggers(&[NUMBERS_FINDER])
            .remove(0);
        assert!(self.coordinator.observe(trigger));
        self.office.front("Finder");
        assert!(
            offered(&mut self.coordinator, &mut self.office, time + 300)
                .await
                .is_none()
        );
        self.office.front("Numbers");
        offered(&mut self.coordinator, &mut self.office, time + 400).await
    }

    fn should_be_filed(&self, review: &str, received: &str, checked: &str) {
        let desk = self.office.0.borrow();
        let rows = &desk.tables["Invoice orders"];
        assert_eq!(rows[3], ["PO-041", "10", received, checked, review]);
        assert_eq!(rows[4], ["PO-042", "6", "", "", ""]);
        assert_eq!(desk.folders["Intake"], ["PO-042.txt"]);
        assert_eq!(desk.folders[review], ["PO-041.txt"]);
        let other = if review == "Receiving review" {
            "Ready for review"
        } else {
            "Receiving review"
        };
        assert!(desk.folders[other].is_empty());
    }
}

#[tokio::test]
async fn traced_escape_never_executes() {
    use carry_trace::{Fact, Presentation};

    let (office, events) = traced_numbers_finder(Presentation::Esc, false).await;
    assert!(office.log().is_empty());
    assert!(
        !events
            .iter()
            .any(|event| matches!(event.fact, Fact::Effect { .. }))
    );
}

#[tokio::test]
async fn traced_stale_tab_rejects_before_writes() {
    use carry_trace::{Fact, Presentation, ResultKind};

    let (office, events) = traced_numbers_finder(Presentation::Tab, true).await;
    assert!(office.log().is_empty());
    assert!(events.iter().any(|event| event.fact
        == Fact::Acceptance {
            result: ResultKind::Rejected
        }));
    assert!(
        !events
            .iter()
            .any(|event| matches!(event.fact, Fact::Effect { .. }))
    );
}

#[tokio::test]
async fn corrected_invoice_requires_the_checked_revision_and_separate_acceptance() {
    let mut desk = InvoiceDesk::new();
    desk.update("10", "Yes");

    assert!(desk.offer_on_return(1_000).await.is_none());
    desk.should_be_filed("Receiving review", "10", "Yes");

    desk.update("10", "v2");
    let correction = desk
        .offer_on_return(2_000)
        .await
        .expect("offer corrected receipt");
    desk.should_be_filed("Receiving review", "10", "v2");

    let (result, _) = tab(&mut desk.coordinator, correction, &mut desk.office);
    assert!(verified(&result.unwrap().applied));
    desk.should_be_filed("Ready for review", "10", "v2");
    assert!(desk.offer_on_return(3_000).await.is_none());
}

#[tokio::test]
async fn invoice_handoff_rechecks_received_quantity_before_either_write() {
    let fixture =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../e2e/fixtures/invoice");
    let (_, mut coordinator) = LiveConfig::load(&fixture.join("live.json"))
        .unwrap()
        .into_parts();
    let csv = std::fs::read_to_string(fixture.join("Carry Invoice Orders.csv")).unwrap();
    let rows = csv
        .lines()
        .map(|line| line.split(',').map(str::to_owned).collect())
        .collect();
    let mut office = office();
    {
        let mut desk = office.0.borrow_mut();
        desk.tables.insert("Invoice orders".into(), rows);
        desk.folders
            .insert("Intake".into(), vec!["PO-041.txt".into()]);
        desk.folders.insert("Receiving review".into(), Vec::new());
    }
    let update_received = |office: &Shared, value: &str| {
        let mut desk = office.0.borrow_mut();
        let rows = desk.tables.get_mut("Invoice orders").unwrap();
        rows[3][2] = value.into();
        rows[3][3] = "Yes".into();
    };
    update_received(&office, "8");
    office.front("Numbers");
    let triggers = Stream::new()
        .select(1_000, "Numbers", "PO-041")
        .select(1_200, "Finder", "PO-041.txt")
        .triggers(&[NUMBERS_FINDER]);
    assert!(coordinator.observe(triggers[0].clone()));
    let offer = offered(&mut coordinator, &mut office, 1_300).await.unwrap();
    assert_eq!(offer.changes().len(), 2);

    update_received(&office, "9");
    let (result, _) = tab(&mut coordinator, offer, &mut office);
    assert_eq!(result.err(), Some(Declined::Changed));
    assert!(office.log().is_empty());
    assert_eq!(office.files("Intake"), ["PO-041.txt"]);
    assert!(office.files("Receiving review").is_empty());
}

#[tokio::test]
async fn two_workflows_each_offer_once_and_tab_applies_and_verifies() {
    let mut office = office();
    let mut coordinator = Coordinator::new(templates());

    let triggers = mail_then_numbers("P-301").triggers(&ALL);
    assert_eq!(triggers.len(), 1);
    assert_eq!(triggers[0].candidate.workflow_id, "mail-to-numbers");
    assert!(coordinator.observe(triggers[0].clone()));
    office.front("Numbers");
    let offer = offered(&mut coordinator, &mut office, 1_500).await.unwrap();
    assert_eq!(offer.app(), "Numbers");
    assert_eq!(offer.changes().len(), 1);
    let Target::Cells { row, values, .. } = &offer.changes()[0].target else {
        panic!("a cells change");
    };
    assert_eq!(
        (row.as_str(), values[0].value.as_str()),
        ("P-301", "Vendor review")
    );
    let (done, _) = tab(&mut coordinator, offer, &mut office);
    assert!(verified(&done.unwrap().applied));
    assert_eq!(office.cell("P-301", "Queue"), "Vendor review");
    assert!(
        offered(&mut coordinator, &mut office, 1_600)
            .await
            .is_none()
    );

    let triggers = numbers_then_finder("P-302").triggers(&ALL);
    assert_eq!(triggers.len(), 1);
    assert_eq!(triggers[0].candidate.workflow_id, "numbers-to-finder");
    coordinator.observe(triggers[0].clone());
    office.front("Finder");
    assert!(
        offered(&mut coordinator, &mut office, 1_700)
            .await
            .is_none()
    );
    assert_eq!(coordinator.waiting(), Some("Numbers"));
    office.front("Numbers");
    let offer = offered(&mut coordinator, &mut office, 2_000).await.unwrap();
    let kinds = offer
        .changes()
        .iter()
        .map(|change| change.target.kind())
        .collect::<Vec<_>>();
    assert_eq!(kinds, ["cells", "file"]);
    let (done, _) = tab(&mut coordinator, offer, &mut office);
    let done = done.unwrap();
    assert!(verified(&done.applied));
    assert_eq!(done.receipt().title, "Both changes verified");
    assert_eq!(office.cell("P-302", "Queue"), "Purchasing");
    assert_eq!(office.files("Purchasing"), ["P-302.txt"]);
    assert!(!office.files(INTAKE).contains(&"P-302.txt".to_owned()));
    assert!(
        offered(&mut coordinator, &mut office, 2_100)
            .await
            .is_none()
    );
}

#[tokio::test]
async fn escape_writes_nothing_and_the_same_evidence_is_not_offered_again() {
    let mut office = office();
    let mut coordinator = Coordinator::new(templates());
    let trigger = mail_then_numbers("P-303").triggers(&ALL).remove(0);
    coordinator.observe(trigger.clone());
    office.front("Numbers");
    let offer = offered(&mut coordinator, &mut office, 1_500).await.unwrap();
    offer.end(OfferExit::Dismissed);
    assert!(office.log().is_empty());
    assert_eq!(office.cell("P-303", "Queue"), "");

    coordinator.observe(trigger);
    assert!(
        offered(&mut coordinator, &mut office, 1_600)
            .await
            .is_none()
    );
    let again = Stream::new()
        .select(5_000, "Mail", "P-303")
        .select(5_200, "Numbers", "P-303")
        .triggers(&ALL)
        .remove(0);
    coordinator.observe(again);
    assert!(
        offered(&mut coordinator, &mut office, 5_300)
            .await
            .is_none()
    );
    assert!(office.log().is_empty());
}

#[tokio::test]
async fn the_prefix_an_expired_pair_and_a_duplicate_pair_offer_nothing() {
    let prefix =
        Stream::new()
            .select(1_000, "Numbers", "P-302")
            .select(1_300, "Finder", "P-399.txt");
    assert!(prefix.triggers(&ALL).is_empty());

    let expired =
        Stream::new()
            .select(1_000, "Numbers", "P-302")
            .select(40_000, "Finder", "P-302.txt");
    assert!(expired.triggers(&ALL).is_empty());

    let twice = Stream::new()
        .select(1_000, "Numbers", "P-302")
        .select(1_300, "Finder", "P-302.txt")
        .select(1_400, "Finder", "P-302.txt");
    let triggers = twice.triggers(&ALL);
    assert_eq!(triggers.len(), 1);

    let mut office = office();
    office.front("Numbers");
    let mut coordinator = Coordinator::new(templates());
    for trigger in [triggers[0].clone(), triggers[0].clone()] {
        coordinator.observe(trigger);
    }
    let offer = offered(&mut coordinator, &mut office, 1_500).await;
    assert!(offer.is_some());
    offer.unwrap().end(OfferExit::Dismissed);
    coordinator.observe(triggers[0].clone());
    assert!(
        offered(&mut coordinator, &mut office, 1_600)
            .await
            .is_none()
    );
    assert!(office.log().is_empty());
}

#[tokio::test]
async fn a_second_workflow_for_the_same_item_keeps_the_first_candidate() {
    let triggers = numbers_then_finder("P-302")
        .select(1_900, "Numbers", "P-302")
        .triggers(&ALL);
    let workflows = triggers
        .iter()
        .map(|trigger| trigger.candidate.workflow_id.as_str())
        .collect::<Vec<_>>();
    assert_eq!(workflows, ["numbers-to-finder", "finder-to-numbers"]);

    let mut office = office();
    office.front("Numbers");
    let mut coordinator = Coordinator::new(templates());
    for trigger in &triggers {
        assert!(coordinator.observe(trigger.clone()));
    }
    let offer = offered(&mut coordinator, &mut office, 2_000).await.unwrap();
    assert_eq!(offer.changes().len(), 2);
    let ready = coordinator.due(&mut office, 2_000);
    assert!(ready.is_none());
    offer.end(OfferExit::Dismissed);
    coordinator.observe(triggers[1].clone());
    assert!(
        offered(&mut coordinator, &mut office, 2_100)
            .await
            .is_none()
    );
    assert!(office.log().is_empty());
}

#[tokio::test]
async fn a_second_workflow_for_the_shown_item_keeps_tab_working() {
    let triggers = numbers_then_finder("P-302")
        .select(1_900, "Numbers", "P-302")
        .triggers(&ALL);
    let mut office = office();
    office.front("Numbers");
    let mut coordinator = Coordinator::new(templates());
    assert!(coordinator.observe(triggers[0].clone()));
    let offer = offered(&mut coordinator, &mut office, 2_000).await.unwrap();
    assert!(coordinator.observe(triggers[1].clone()));
    assert!(coordinator.due(&mut office, 2_000).is_none());
    let (done, _) = tab(&mut coordinator, offer, &mut office);
    assert!(verified(&done.unwrap().applied));
    assert_eq!(office.cell("P-302", "Queue"), "Purchasing");
}

#[tokio::test]
async fn a_dismissed_offer_lets_a_later_trigger_for_its_item_be_decided_again() {
    let triggers = numbers_then_finder("P-302")
        .select(1_900, "Numbers", "P-302")
        .triggers(&ALL);
    let mut office = office();
    office.front("Numbers");
    let mut coordinator = Coordinator::new(templates());
    coordinator.observe(triggers[0].clone());
    let offer = offered(&mut coordinator, &mut office, 2_000).await.unwrap();
    coordinator.end(offer, OfferExit::Dismissed);
    office.set("P-302", "Category", "New vendor");
    coordinator.observe(triggers[1].clone());
    let again = offered(&mut coordinator, &mut office, 2_100).await.unwrap();
    let shown = serde_json::to_string(again.changes()).unwrap();
    assert!(shown.contains("Vendor review"), "{shown}");
    assert!(office.log().is_empty());
}

#[tokio::test]
async fn switching_items_during_a_delayed_decision_offers_nothing_stale() {
    let mut office = office();
    office.front("Numbers");
    let mut coordinator = Coordinator::new(templates());
    let first = mail_then_numbers("P-301").triggers(&ALL).remove(0);
    let second = Stream::new()
        .select(2_000, "Mail", "P-302")
        .select(2_300, "Numbers", "P-302")
        .triggers(&ALL)
        .remove(0);

    coordinator.observe(first);
    let ready = coordinator.due(&mut office, 1_500).unwrap();
    let late = Coordinator::decide(ready, None);
    coordinator.observe(second);
    let decided = late.await;
    assert!(settle(&mut coordinator, decided, &mut office, 2_400).is_none());
    assert!(office.log().is_empty());
    assert_eq!(office.cell("P-301", "Queue"), "");

    let offer = offered(&mut coordinator, &mut office, 2_400).await.unwrap();
    let shown = serde_json::to_string(offer.changes()).unwrap();
    assert!(shown.contains("P-302"));
    assert!(!shown.contains("P-301"), "{shown}");
    let (done, _) = tab(&mut coordinator, offer, &mut office);
    assert!(verified(&done.unwrap().applied));
    assert_eq!(office.cell("P-302", "Queue"), "Purchasing");
    assert_eq!(office.cell("P-301", "Queue"), "");
}

#[tokio::test]
async fn a_switch_while_an_offer_shows_stops_tab_from_writing() {
    let mut office = office();
    office.front("Numbers");
    let mut coordinator = Coordinator::new(templates());
    coordinator.observe(mail_then_numbers("P-301").triggers(&ALL).remove(0));
    let offer = offered(&mut coordinator, &mut office, 1_500).await.unwrap();
    coordinator.observe(
        Stream::new()
            .select(2_000, "Mail", "P-302")
            .select(2_300, "Numbers", "P-302")
            .triggers(&ALL)
            .remove(0),
    );
    let (done, _) = tab(&mut coordinator, offer, &mut office);
    assert_eq!(done.err(), Some(Declined::Changed));
    assert!(office.log().is_empty());
}

fn pending_row() -> (Coordinator, Shared, Trigger) {
    let office = office();
    office.front("Numbers");
    let mut coordinator = Coordinator::new(templates());
    let trigger = mail_then_numbers("P-301").triggers(&ALL).remove(0);
    coordinator.observe(trigger.clone());
    (coordinator, office, trigger)
}

async fn stage(coordinator: &mut Coordinator, office: &mut Shared, now_ms: u64) -> Option<Staged> {
    let ready = coordinator.due(office, now_ms)?;
    let decided = Coordinator::decide(ready, None).await;
    office.0.borrow_mut().now_ms = now_ms;
    let desk = office.clone();
    coordinator.settle(decided, office, |coordinator| desk.sync(coordinator))
}

fn switch_item(desk: &mut Office) {
    desk.queued = Some(numbers_then_finder("P-302").triggers(&ALL).remove(0));
    desk.now_ms = 1_600;
}

#[tokio::test]
async fn a_trigger_queued_during_the_fresh_read_supersedes_the_first_offer() {
    let (mut coordinator, mut office, _) = pending_row();
    office.during_read(2, switch_item);
    let stale = stage(&mut coordinator, &mut office, 1_500).await;
    assert!(stale.is_none(), "a trigger arrived during the reread");
    let next = offered(&mut coordinator, &mut office, 1_700).await.unwrap();
    assert!(matches!(&next.changes()[0].target, Target::Cells { row, .. } if row == "P-302"));
    assert!(office.log().is_empty());
}

#[tokio::test]
async fn expiry_during_the_fresh_read_suppresses_presentation() {
    let (mut coordinator, mut office, trigger) = pending_row();
    let deadline = trigger.candidate.expires_at_ms;
    office.during_read(2, |desk| desk.now_ms += 1);
    let stale = stage(&mut coordinator, &mut office, deadline).await;
    assert!(stale.is_none(), "the deadline passed during the reread");
    assert_eq!(reads(&office), 2);
    assert!(office.log().is_empty());
}

#[tokio::test]
async fn a_new_item_during_layout_blocks_display_and_remains_pending() {
    let (mut coordinator, mut office, _) = pending_row();
    let staged = stage(&mut coordinator, &mut office, 1_500).await.unwrap();
    let next = numbers_then_finder("P-302").triggers(&ALL).remove(0);
    let shown = coordinator.present(staged, &mut office, |coordinator| {
        coordinator.observe(next);
        1_600
    });
    assert!(shown.is_none());
    let next = offered(&mut coordinator, &mut office, 1_700).await.unwrap();
    assert!(matches!(&next.changes()[0].target, Target::Cells { row, .. } if row == "P-302"));
    assert!(office.log().is_empty());
}

#[tokio::test]
async fn an_offer_that_expires_during_layout_is_not_shown() {
    let (mut coordinator, mut office, trigger) = pending_row();
    let deadline = trigger.candidate.expires_at_ms;
    let staged = stage(&mut coordinator, &mut office, deadline)
        .await
        .unwrap();
    assert!(
        coordinator
            .present(staged, &mut office, |_| deadline + 1)
            .is_none()
    );
    assert!(office.log().is_empty());
}

#[tokio::test]
async fn a_duplicate_during_layout_keeps_the_original_decision_and_trace() {
    let (templates, client, http) = model_fixture();
    let mut office = office();
    office.front("Numbers");
    office.set("P-303", "Category", "Brand-new supplier");
    let mut coordinator = Coordinator::new(templates);
    let trigger = numbers_then_finder("P-303").triggers(&ALL).remove(0);
    coordinator.observe(trigger.clone());
    let ready = coordinator.due(&mut office, 1_700).unwrap();
    let decided = Coordinator::decide(ready, Some(description(&client))).await;
    let staged = coordinator.settle(decided, &mut office, |_| 1_700).unwrap();
    let shown = coordinator.present(staged, &mut office, |coordinator| {
        coordinator.observe(trigger);
        1_800
    });
    let trace = shown
        .expect("same item and session")
        .end(OfferExit::Dismissed);
    assert!(trace.model_called());
    assert_eq!(http.requests().len(), 1);
    assert!(coordinator.due(&mut office, 1_900).is_none());
    assert_eq!(reads(&office), 2);
}

#[tokio::test]
async fn losing_focus_during_layout_does_not_consume_an_unshown_revision() {
    let (mut coordinator, mut office, trigger) = pending_row();
    let candidate = stage(&mut coordinator, &mut office, 1_500).await.unwrap();
    office.front("Finder");
    assert!(
        coordinator
            .present(candidate, &mut office, |_| 1_600)
            .is_none()
    );

    office.front("Numbers");
    coordinator.observe(trigger);
    let retry = offered(&mut coordinator, &mut office, 1_700).await;
    assert!(retry.is_some(), "the first offer was never drawn");
    assert!(office.log().is_empty());
}

#[tokio::test]
async fn an_expired_tab_stops_before_reading_or_building_adapters() {
    let (mut coordinator, mut office, trigger) = pending_row();
    let deadline = trigger.candidate.expires_at_ms;
    let offer = offered(&mut coordinator, &mut office, deadline)
        .await
        .unwrap();
    office.0.borrow_mut().now_ms = deadline + 1;
    let (result, trace) = tab(&mut coordinator, offer, &mut office);
    assert_eq!(result.err(), Some(Declined::Changed));
    assert_eq!(reads(&office), 2);
    assert!(office.log().is_empty());
    let body = langfuse_body(&trace).await;
    assert_eq!(body["scores"]["accepted"], 1.);
    assert_eq!(body["scores"]["context_changed"], 1.);
    assert_eq!(body["scores"]["verified_completion"], 0.);
}

#[tokio::test]
async fn expiry_during_the_tab_read_blocks_every_adapter() {
    let (mut coordinator, mut office, trigger) = pending_row();
    let deadline = trigger.candidate.expires_at_ms;
    let offer = offered(&mut coordinator, &mut office, deadline)
        .await
        .unwrap();
    office.during_read(3, |desk| desk.now_ms += 1);
    let (result, _) = tab(&mut coordinator, offer, &mut office);
    assert_eq!(result.err(), Some(Declined::Changed));
    assert_eq!(reads(&office), 3);
    assert!(office.log().is_empty());
}

#[tokio::test]
async fn lost_focus_during_the_tab_read_blocks_every_adapter() {
    let (mut coordinator, mut office, _) = pending_row();
    let offer = offered(&mut coordinator, &mut office, 1_500).await.unwrap();
    office.during_read(3, |desk| desk.front = "Finder".into());
    let (result, _) = tab(&mut coordinator, offer, &mut office);
    assert_eq!(result.err(), Some(Declined::Changed));
    assert!(office.log().is_empty());
}

#[tokio::test]
async fn a_new_trigger_during_the_tab_read_blocks_every_adapter() {
    let (mut coordinator, mut office, _) = pending_row();
    let offer = offered(&mut coordinator, &mut office, 1_500).await.unwrap();
    office.during_read(3, switch_item);
    let (result, _) = tab(&mut coordinator, offer, &mut office);
    assert_eq!(result.err(), Some(Declined::Changed));
    assert_eq!(coordinator.waiting(), Some("Numbers"));
    assert!(office.log().is_empty());
}

#[tokio::test]
async fn a_switch_during_adapter_preflight_leaves_the_new_item_pending() {
    let (mut coordinator, mut office, _) = pending_row();
    let offer = offered(&mut coordinator, &mut office, 1_500).await.unwrap();
    office.during_read(4, switch_item);
    let (result, _) = tab(&mut coordinator, offer, &mut office);
    assert_eq!(office.cell("P-301", "Queue"), "");
    assert_eq!(office.log(), ["adapter cells"]);
    assert_eq!(reads(&office), 4);
    assert_eq!(
        result.unwrap().applied,
        [Applied::Outcome(Outcome::ContextChanged)]
    );
    let next = offered(&mut coordinator, &mut office, 1_700).await.unwrap();
    assert!(matches!(&next.changes()[0].target, Target::Cells { row, .. } if row == "P-302"));
}

#[tokio::test]
async fn expiry_during_adapter_apply_prevents_the_write() {
    let (mut coordinator, mut office, trigger) = pending_row();
    let deadline = trigger.candidate.expires_at_ms;
    let offer = offered(&mut coordinator, &mut office, deadline)
        .await
        .unwrap();
    office.during_read(5, |desk| desk.now_ms += 1);
    let (result, trace) = tab(&mut coordinator, offer, &mut office);
    assert_eq!(office.cell("P-301", "Queue"), "");
    assert_eq!(office.log(), ["adapter cells"]);
    assert_eq!(reads(&office), 5);
    assert_eq!(
        result.unwrap().applied,
        [Applied::Outcome(Outcome::ContextChanged)]
    );
    let body = langfuse_body(&trace).await;
    assert_eq!(body["scores"]["context_changed"], 1.);
    assert_eq!(body["scores"]["verified_completion"], 0.);
}

#[tokio::test]
async fn a_switch_during_adapter_readback_keeps_the_receipt_and_stops_the_file_move() {
    let mut office = office();
    office.front("Numbers");
    let mut coordinator = Coordinator::new(templates());
    coordinator.observe(numbers_then_finder("P-301").triggers(&ALL).remove(0));
    let offer = offered(&mut coordinator, &mut office, 1_600).await.unwrap();
    office.during_read(6, switch_item);
    let (done, _) = tab(&mut coordinator, offer, &mut office);
    assert_eq!(office.cell("P-301", "Queue"), "Vendor review");
    assert!(office.files("Vendor review").is_empty());
    assert_eq!(
        done.unwrap().applied,
        [
            Applied::Outcome(Outcome::Verified),
            Applied::Outcome(Outcome::ContextChanged),
        ]
    );
    assert_eq!(reads(&office), 7);
    assert_eq!(coordinator.waiting(), Some("Numbers"));
}

#[tokio::test]
async fn a_visible_offer_retires_at_expiry_without_an_acceptance_or_another_read() {
    let (mut coordinator, mut office, trigger) = pending_row();
    let deadline = trigger.candidate.expires_at_ms;
    let offer = offered(&mut coordinator, &mut office, deadline)
        .await
        .unwrap();
    assert!(coordinator.retirement(&offer, |_| deadline).is_none());
    let exit = coordinator.retirement(&offer, |_| deadline + 1).unwrap();
    assert!(matches!(exit, OfferExit::TimedOut));
    let body = langfuse_body(&offer.end(exit)).await;
    assert!(body["scores"].is_null());
    assert_eq!(reads(&office), 2);
    assert!(office.log().is_empty());
}

#[tokio::test]
async fn a_visible_offer_ignores_a_duplicate_and_retires_for_a_new_item_without_tab() {
    let (mut coordinator, mut office, trigger) = pending_row();
    let offer = offered(&mut coordinator, &mut office, 1_500).await.unwrap();
    office.0.borrow_mut().queued = Some(trigger);
    assert!(coordinator.retirement(&offer, |c| office.sync(c)).is_none());
    switch_item(&mut office.0.borrow_mut());
    let exit = coordinator.retirement(&offer, |c| office.sync(c)).unwrap();
    assert!(offer.end(exit).superseded());
    let next = offered(&mut coordinator, &mut office, 1_700).await.unwrap();
    assert!(matches!(&next.changes()[0].target, Target::Cells { row, .. } if row == "P-302"));
    assert!(office.log().is_empty());
}

#[tokio::test]
async fn interruption_without_tab_leaves_acceptance_unscored() {
    let (mut coordinator, mut office, _) = pending_row();
    let offer = offered(&mut coordinator, &mut office, 1_500).await.unwrap();
    let trace = offer.end(OfferExit::Superseded);
    assert!(trace.superseded());
    let body = langfuse_body(&trace).await;
    assert!(body["scores"].is_null(), "{body}");
    let spans = body["spans"].to_string();
    assert!(spans.contains("superseded"));
    assert!(!spans.contains("move-and-verify"));
    assert!(office.log().is_empty());
}

#[tokio::test]
async fn a_cross_app_match_waits_for_the_same_target_until_its_deadline() {
    let trigger = numbers_then_finder("P-302").triggers(&ALL).remove(0);
    let deadline = trigger.candidate.expires_at_ms;

    let mut office = office();
    let mut coordinator = Coordinator::new(templates());
    coordinator.observe(trigger.clone());
    office.front("Finder");
    for now in [1_700, 5_000, deadline] {
        assert!(offered(&mut coordinator, &mut office, now).await.is_none());
    }
    office.front("Numbers");
    assert!(
        offered(&mut coordinator, &mut office, deadline)
            .await
            .is_some()
    );

    let mut office = self::office();
    let mut coordinator = Coordinator::new(templates());
    coordinator.observe(trigger.clone());
    office.front("Finder");
    assert!(
        offered(&mut coordinator, &mut office, 1_700)
            .await
            .is_none()
    );
    office.front("Numbers");
    assert!(
        offered(&mut coordinator, &mut office, deadline + 1)
            .await
            .is_none()
    );
    assert!(
        offered(&mut coordinator, &mut office, deadline)
            .await
            .is_none()
    );
    assert_eq!(coordinator.waiting(), None);

    let mut office = self::office();
    let mut coordinator = Coordinator::new(templates());
    coordinator.observe(trigger);
    office.front("Numbers");
    let elsewhere = office.0.borrow_mut().tables.remove(TABLE).unwrap();
    assert!(
        offered(&mut coordinator, &mut office, 1_700)
            .await
            .is_none()
    );
    office.0.borrow_mut().tables.insert(TABLE.into(), elsewhere);
    assert!(
        offered(&mut coordinator, &mut office, 1_800)
            .await
            .is_some()
    );
    assert!(office.log().is_empty());
}

#[tokio::test]
async fn a_stale_reread_on_tab_writes_nothing() {
    let mut office = office();
    office.front("Numbers");
    let mut coordinator = Coordinator::new(templates());
    coordinator.observe(numbers_then_finder("P-301").triggers(&ALL).remove(0));
    let offer = offered(&mut coordinator, &mut office, 1_700).await.unwrap();
    office.set("P-301", "Category", "Renewal");
    let (done, _) = tab(&mut coordinator, offer, &mut office);
    assert_eq!(done.err(), Some(Declined::Changed));
    assert!(office.log().is_empty());
    assert_eq!(office.files(INTAKE).len(), 3);

    let mut office = self::office();
    office.front("Numbers");
    let mut coordinator = Coordinator::new(templates());
    coordinator.observe(numbers_then_finder("P-303").triggers(&ALL).remove(0));
    let offer = offered(&mut coordinator, &mut office, 1_700).await.unwrap();
    office.0.borrow_mut().unreadable = true;
    let (done, _) = tab(&mut coordinator, offer, &mut office);
    assert_eq!(done.err(), Some(Declined::Unread));
    assert!(office.log().is_empty());
}

#[tokio::test]
async fn work_already_done_and_unknown_items_stay_quiet() {
    let mut office = office();
    office.front("Numbers");
    office.set("P-301", "Queue", "Vendor review");
    let mut coordinator = Coordinator::new(templates());
    coordinator.observe(mail_then_numbers("P-301").triggers(&ALL).remove(0));
    let ready = coordinator.due(&mut office, 1_500).unwrap();
    let mut checkpoints = Vec::new();
    let decision = Coordinator::decide_recording(ready, None, |checkpoint| {
        checkpoints.push(serde_json::to_value(checkpoint).unwrap());
    })
    .await;
    assert!(
        coordinator
            .settle(decision, &mut office, |_| 1_500)
            .is_none()
    );
    assert_eq!(checkpoints.len(), 1);
    assert_eq!(checkpoints[0]["outcome"]["kind"], "wait");
    assert_eq!(checkpoints[0]["model_called"], false);
    coordinator.observe(mail_then_numbers("P-777").triggers(&ALL).remove(0));
    assert!(
        offered(&mut coordinator, &mut office, 1_500)
            .await
            .is_none()
    );
    assert!(office.log().is_empty());
}

#[tokio::test]
async fn triggers_whose_facts_name_another_item_or_workflow_are_ignored() {
    let trigger = mail_then_numbers("P-301").triggers(&ALL).remove(0);
    let mut forged = trigger.clone();
    forged.facts.push(NamedSignal {
        value: Some(SignalValue::Text("P-302".into())),
        ..trigger.facts[0].clone()
    });
    let mut unknown = trigger;
    unknown.candidate.workflow_id = "unknown-workflow".into();
    let mut coordinator = Coordinator::new(templates());
    assert!(!coordinator.observe(forged));
    assert!(!coordinator.observe(unknown));
    let mut office = office();
    office.front("Numbers");
    assert!(
        offered(&mut coordinator, &mut office, 1_500)
            .await
            .is_none()
    );
}

#[tokio::test]
async fn pausing_drops_the_pending_candidate() {
    let mut office = office();
    office.front("Numbers");
    let mut coordinator = Coordinator::new(templates());
    coordinator.observe(mail_then_numbers("P-301").triggers(&ALL).remove(0));
    coordinator.interrupt();
    assert!(
        offered(&mut coordinator, &mut office, 1_500)
            .await
            .is_none()
    );
    assert_eq!(coordinator.waiting(), None);
    assert_eq!(office.0.borrow().reads, 0);
}

#[tokio::test]
async fn a_text_routine_fills_the_focused_form_from_history() {
    let template = RoutineTemplate::from_json(
        json!({
            "schema_version": 1,
            "workflow_id": "finder-to-numbers",
            "history": {"app": "Numbers", "table": TABLE, "facts": ["Category"], "values": ["Supplier"]},
            "slots": [{"kind": "text", "app": "Forms", "fields": [
                {"label": "Vendor", "column": "Supplier", "rule": {"current": "Supplier"}}
            ]}]
        })
        .to_string()
        .as_bytes(),
    )
    .unwrap();
    let mut office = office();
    office
        .0
        .borrow_mut()
        .fields
        .push(("Vendor".into(), String::new()));
    office.front("Forms");
    let mut coordinator = Coordinator::new(vec![template]);
    let trigger = Stream::new()
        .select(1_000, "Finder", "P-303.txt")
        .select(1_200, "Numbers", "P-303")
        .triggers(&[FINDER_NUMBERS])
        .remove(0);
    coordinator.observe(trigger);
    let offer = offered(&mut coordinator, &mut office, 1_300).await.unwrap();
    assert_eq!(offer.changes()[0].target.kind(), "text");
    let (done, _) = tab(&mut coordinator, offer, &mut office);
    assert!(verified(&done.unwrap().applied));
    assert_eq!(office.0.borrow().fields[0].1, "Kestrel Lamps");
}

#[tokio::test]
async fn each_trace_links_locally_to_its_evidence() {
    let mut office = office();
    office.front("Numbers");
    let mut coordinator = Coordinator::new(templates());
    let trigger = mail_then_numbers("P-301").triggers(&ALL).remove(0);
    coordinator.observe(trigger.clone());
    let offer = offered(&mut coordinator, &mut office, 1_500).await.unwrap();
    let id = offer.trace_id().to_owned();
    let trace = offer.end(OfferExit::Dismissed);
    assert_eq!(trace.id(), id);
    let evidence = coordinator.evidence(&id).unwrap();
    assert_eq!(evidence.workflow_id, "mail-to-numbers");
    assert_eq!(evidence.session_id, SESSION);
    assert_eq!(
        evidence.evidence_event_ids,
        trigger.candidate.evidence_event_ids
    );
    assert!(coordinator.evidence("another-trace").is_none());
}

fn private(trigger: &Trigger) -> Vec<String> {
    let mut private = vec![
        trigger.session_id.clone(),
        trigger.candidate.request_id.clone(),
        "Kestrel Lamps".into(),
        "Juniper Desks".into(),
    ];
    private.extend(trigger.candidate.evidence_event_ids.iter().cloned());
    private.extend(trigger.facts.iter().map(|fact| fact.observation_id.clone()));
    private
}

async fn langfuse_body(trace: &Trace) -> Value {
    let bodies = Arc::new(Mutex::new(json!({})));
    let spans = Arc::clone(&bodies);
    let scores = Arc::clone(&bodies);
    let router = Router::new()
        .route(
            "/api/public/otel/v1/traces",
            post(move |Json(body): Json<Value>| async move {
                spans.lock().unwrap()["spans"] = body;
                Json(json!({}))
            }),
        )
        .route(
            "/api/public/scores",
            post(move |Json(batch): Json<Vec<Value>>| async move {
                let mut output = scores.lock().unwrap();
                for score in batch {
                    output["scores"][score["name"].as_str().unwrap()] = score["value"].clone();
                }
                StatusCode::ACCEPTED
            }),
        );
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    Langfuse::new(&url, "pk".into(), "sk".into())
        .unwrap()
        .export(trace, None, &[])
        .await
        .unwrap();
    bodies.lock().unwrap().clone()
}

fn model_fixture() -> (Vec<RoutineTemplate>, OpenAI, RecordingHttpClient) {
    let template = NUMBERS_FINDER_ROUTINE.replacen("\"slots\"", "\"model\": true, \"slots\"", 1);
    let templates = vec![RoutineTemplate::from_json(template.as_bytes()).unwrap()];
    let http = RecordingHttpClient::new(completion(json!({"selection": 1})).to_string());
    let client = OpenAIConfig::new("test").connect(http.clone());
    (templates, client, http)
}

fn description(client: &OpenAI) -> Matcher<'_> {
    Matcher::Description {
        client,
        model: "test-model",
        identity: &[],
    }
}

#[tokio::test]
async fn trigger_facts_never_reach_the_model_or_langfuse() {
    let (templates, client, http) = model_fixture();
    let model = description(&client);

    let mut office = office();
    office.front("Numbers");
    office.set("P-303", "Category", "Brand-new supplier");
    let trigger = numbers_then_finder("P-303").triggers(&ALL).remove(0);
    let mut local = Coordinator::new(self::templates());
    local.observe(trigger.clone());
    let ready = local.due(&mut office, 1_700).unwrap();
    let decided = Coordinator::decide(ready, Some(model)).await;
    assert!(settle(&mut local, decided, &mut office, 1_700).is_none());
    assert!(
        http.requests().is_empty(),
        "the model is opt-in per routine"
    );

    let mut coordinator = Coordinator::new(templates.clone());
    coordinator.observe(trigger.clone());
    let ready = coordinator.due(&mut office, 1_700).unwrap();
    let decided = Coordinator::decide(ready, Some(model)).await;
    let offer = settle(&mut coordinator, decided, &mut office, 1_700).unwrap();
    let requests = http.requests();
    assert_eq!(requests.len(), 1);
    let prompt = String::from_utf8(requests[0].body.to_vec()).unwrap();
    assert!(prompt.contains("Brand-new supplier"));
    let (done, trace) = tab(&mut coordinator, offer, &mut office);
    assert!(verified(&done.unwrap().applied));
    let exported = langfuse_body(&trace).await.to_string();
    for secret in private(&trigger) {
        assert!(!prompt.contains(&secret), "{secret} reached the model");
        assert!(!exported.contains(&secret), "{secret} reached Langfuse");
    }

    let mut office = self::office();
    office.front("Numbers");
    let trigger = numbers_then_finder("P-302").triggers(&ALL).remove(0);
    let mut coordinator = Coordinator::new(templates);
    coordinator.observe(trigger.clone());
    let ready = coordinator.due(&mut office, 1_700).unwrap();
    let decided = Coordinator::decide(ready, Some(model)).await;
    let offer = settle(&mut coordinator, decided, &mut office, 1_700).unwrap();
    assert_eq!(
        http.requests().len(),
        1,
        "an exact match never asks the model"
    );
    let trace = offer.end(OfferExit::Dismissed);
    let exported = langfuse_body(&trace).await.to_string();
    for secret in private(&trigger) {
        assert!(!exported.contains(&secret), "{secret} reached Langfuse");
    }
}

#[test]
fn a_live_config_pairs_each_workflow_with_the_routine_it_starts() {
    let root =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../desktop/live/purchase.json");
    let config = LiveConfig::load(&root).unwrap();
    assert_eq!(
        config.workflow_ids(),
        ["numbers-to-finder", "finder-to-numbers"]
    );

    let dir = tempfile::tempdir().unwrap();
    let workflows =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../observation/workflows");
    let mismatched = dir.path().join("mismatched.json");
    std::fs::write(
        &mismatched,
        json!({
            "workflows": [{
                "workflow": workflows.join("mail-numbers.json"),
                "routine": workflows.join("numbers-finder.routine.json"),
            }]
        })
        .to_string(),
    )
    .unwrap();
    let error = LiveConfig::load(&mismatched).err().unwrap();
    assert!(error.to_string().contains("mail-to-numbers"), "{error}");
}

fn reads(office: &Shared) -> usize {
    office.0.borrow().reads
}

#[tokio::test]
async fn a_trigger_away_from_the_anchor_prepares_so_its_return_needs_one_fresh_read() {
    let mut office = office();
    office.front("Finder");
    let mut coordinator = Coordinator::new(templates());
    coordinator.observe(numbers_then_finder("P-302").triggers(&ALL).remove(0));

    assert!(
        offered(&mut coordinator, &mut office, 1_700)
            .await
            .is_none()
    );
    assert_eq!(coordinator.waiting(), Some("Numbers"));
    let prepared = reads(&office);
    assert_eq!(prepared, 1, "history is read while Finder is in front");
    for now in [2_000, 5_000, 9_000] {
        assert!(offered(&mut coordinator, &mut office, now).await.is_none());
    }
    assert_eq!(reads(&office), prepared, "waiting reads nothing");

    office.front("Numbers");
    let offer = offered(&mut coordinator, &mut office, 9_500).await.unwrap();
    assert_eq!(reads(&office), prepared + 1, "only the fresh read remains");
    assert_eq!(offer.changes().len(), 2);
    assert_eq!(coordinator.waiting(), None);
    assert!(office.log().is_empty(), "nothing is written before Tab");
    let (done, _) = tab(&mut coordinator, offer, &mut office);
    assert!(verified(&done.unwrap().applied));
    assert_eq!(office.cell("P-302", "Queue"), "Purchasing");
}

#[tokio::test]
async fn a_row_changed_while_prepared_is_reread_and_offers_nothing_stale() {
    let mut office = office();
    office.front("Finder");
    let mut coordinator = Coordinator::new(templates());
    coordinator.observe(numbers_then_finder("P-302").triggers(&ALL).remove(0));
    assert!(
        offered(&mut coordinator, &mut office, 1_700)
            .await
            .is_none()
    );

    office.set("P-302", "Queue", "Purchasing");
    office.front("Numbers");
    assert!(
        offered(&mut coordinator, &mut office, 2_000)
            .await
            .is_none()
    );
    assert!(
        offered(&mut coordinator, &mut office, 2_100)
            .await
            .is_none()
    );
    assert_eq!(coordinator.waiting(), None);
    assert!(office.log().is_empty());
}

#[tokio::test]
async fn changed_history_drops_the_prepared_match_and_allows_a_new_trigger_for_the_same_row() {
    let (templates, client, http) = model_fixture();
    let model = description(&client);
    let mut office = office();
    office.front("Finder");
    let mut coordinator = Coordinator::new(templates);
    let trigger = numbers_then_finder("P-303").triggers(&ALL).remove(0);
    coordinator.observe(trigger.clone());
    let ready = coordinator.due(&mut office, 1_700).unwrap();
    let decided = Coordinator::decide(ready, Some(model)).await;
    assert!(settle(&mut coordinator, decided, &mut office, 1_700).is_none());
    assert!(coordinator.prepared());

    office.set("P-100", "Category", "Special vendor");
    office.front("Numbers");
    let ready = coordinator.due(&mut office, 2_000).unwrap();
    let decided = Coordinator::decide(ready, Some(model)).await;
    assert!(settle(&mut coordinator, decided, &mut office, 2_000).is_none());
    assert!(http.requests().is_empty());
    assert_eq!(coordinator.waiting(), None);
    assert_eq!(reads(&office), 2);

    coordinator.observe(trigger);
    let offer = offered(&mut coordinator, &mut office, 2_100).await.unwrap();
    assert_eq!(offer.runs(), 1);
    assert!(office.log().is_empty());
}

#[tokio::test]
async fn a_new_item_or_a_pause_drops_the_prepared_decision() {
    let mut office = office();
    office.front("Finder");
    let mut coordinator = Coordinator::new(templates());
    coordinator.observe(numbers_then_finder("P-301").triggers(&ALL).remove(0));
    assert!(
        offered(&mut coordinator, &mut office, 1_700)
            .await
            .is_none()
    );
    coordinator.observe(
        Stream::new()
            .select(2_000, "Numbers", "P-302")
            .select(2_300, "Finder", "P-302.txt")
            .triggers(&ALL)
            .remove(0),
    );
    office.front("Numbers");
    let offer = offered(&mut coordinator, &mut office, 2_400).await.unwrap();
    let shown = serde_json::to_string(offer.changes()).unwrap();
    assert!(
        shown.contains("P-302") && !shown.contains("P-301"),
        "{shown}"
    );
    offer.end(OfferExit::Dismissed);

    let mut office = self::office();
    office.front("Finder");
    let mut coordinator = Coordinator::new(templates());
    coordinator.observe(numbers_then_finder("P-303").triggers(&ALL).remove(0));
    assert!(
        offered(&mut coordinator, &mut office, 1_700)
            .await
            .is_none()
    );
    coordinator.interrupt();
    assert_eq!(coordinator.waiting(), None);
    office.front("Numbers");
    let before = reads(&office);
    assert!(
        offered(&mut coordinator, &mut office, 1_800)
            .await
            .is_none()
    );
    assert_eq!(reads(&office), before);
}

#[tokio::test]
async fn a_routine_that_reads_a_form_waits_for_its_app_before_reading() {
    let template = RoutineTemplate::from_json(
        json!({
            "schema_version": 1,
            "workflow_id": "finder-to-numbers",
            "history": {"app": "Numbers", "table": TABLE, "facts": ["Category"], "values": ["Supplier"]},
            "slots": [{"kind": "text", "app": "Forms", "fields": [
                {"label": "Vendor", "column": "Supplier", "rule": {"current": "Supplier"}}
            ]}]
        })
        .to_string()
        .as_bytes(),
    )
    .unwrap();
    let mut office = office();
    office
        .0
        .borrow_mut()
        .fields
        .push(("Vendor".into(), String::new()));
    office.front("Numbers");
    let mut coordinator = Coordinator::new(vec![template]);
    coordinator.observe(
        Stream::new()
            .select(1_000, "Finder", "P-303.txt")
            .select(1_200, "Numbers", "P-303")
            .triggers(&[FINDER_NUMBERS])
            .remove(0),
    );
    assert!(
        offered(&mut coordinator, &mut office, 1_300)
            .await
            .is_none()
    );
    assert_eq!(reads(&office), 0);
    assert_eq!(coordinator.waiting(), Some("Forms"));
    office.front("Forms");
    assert!(
        offered(&mut coordinator, &mut office, 1_400)
            .await
            .is_some()
    );
}

#[tokio::test]
async fn a_model_decision_is_made_ahead_and_not_repeated_on_return() {
    let (templates, client, http) = model_fixture();
    let model = description(&client);
    let mut office = office();
    office.front("Finder");
    office.set("P-303", "Category", "Brand-new supplier");
    let mut coordinator = Coordinator::new(templates);
    coordinator.observe(numbers_then_finder("P-303").triggers(&ALL).remove(0));

    let ready = coordinator.due(&mut office, 1_700).unwrap();
    let decided = Coordinator::decide(ready, Some(model)).await;
    assert!(settle(&mut coordinator, decided, &mut office, 1_700).is_none());
    assert_eq!(http.requests().len(), 1);

    office.front("Numbers");
    let ready = coordinator.due(&mut office, 2_000).unwrap();
    let decided = Coordinator::decide(ready, Some(model)).await;
    let offer = settle(&mut coordinator, decided, &mut office, 2_000).unwrap();
    assert_eq!(http.requests().len(), 1, "the return reuses the decision");
    assert_eq!(offer.changes().len(), 2);
    let trace = offer.end(OfferExit::Dismissed);
    assert!(trace.model_called());
    assert_eq!(
        coordinator.evidence(trace.id()).unwrap().workflow_id,
        "numbers-to-finder"
    );
}

#[tokio::test]
async fn losing_the_window_before_presentation_does_not_send_an_exact_match_to_the_model() {
    let (templates, client, http) = model_fixture();
    let mut coordinator = Coordinator::new(templates);
    let model = description(&client);
    let mut office = office();
    office.front("Numbers");
    let trigger = numbers_then_finder("P-303").triggers(&ALL).remove(0);
    coordinator.observe(trigger.clone());
    let ready = coordinator.due(&mut office, 1700).unwrap();
    office.0.borrow_mut().unreadable = true;
    let decided = Coordinator::decide(ready, Some(model)).await;
    assert!(settle(&mut coordinator, decided, &mut office, 1800).is_none());
    assert!(
        http.requests().is_empty(),
        "a stale exact result is never a semantic miss"
    );
    assert_eq!(office.0.borrow().reads, 2);
    office.0.borrow_mut().unreadable = false;
    coordinator.observe(trigger);
    assert!(offered(&mut coordinator, &mut office, 2000).await.is_some());
}

fn handoff_office() -> Shared {
    let office = office();
    {
        let mut desk = office.0.borrow_mut();
        let grid = desk.tables.get_mut(TABLE).unwrap();
        for row in [
            ["P-104", "Northstar Print", "New vendor", ""],
            ["P-105", "Harbor Ink", "Renewal", ""],
        ] {
            grid.push(row.map(str::to_owned).to_vec());
        }
        desk.folders
            .insert(INTAKE.into(), vec!["P-104.txt".into(), "P-105.txt".into()]);
    }
    office
}

fn handoff(events: usize) -> (Vec<Trigger>, Coordinator) {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../desktop/live/purchase.json");
    let (config, coordinator) = LiveConfig::load(&path).unwrap().into_parts();
    let lines: String = HANDOFF
        .lines()
        .take(events)
        .map(|line| format!("{line}\n"))
        .collect();
    let source = LiveSource::replay_observations(config, Cursor::new(lines), Duration::ZERO);
    source.wait(Duration::from_secs(5));
    (
        std::iter::from_fn(|| source.try_recv()).collect(),
        coordinator,
    )
}

fn evidence(trigger: &Trigger) -> (&str, &str, [&str; 2]) {
    (
        trigger.candidate.workflow_id.as_str(),
        trigger.candidate.request_id.as_str(),
        trigger
            .candidate
            .evidence_event_ids
            .each_ref()
            .map(String::as_str),
    )
}

#[tokio::test]
async fn the_recorded_handoff_waits_in_finder_and_offers_once_on_the_return_to_numbers() {
    let (before, _) = handoff(5);
    assert!(before.is_empty(), "the wrong file must not match");

    let (triggers, mut coordinator) = handoff(6);
    assert_eq!(triggers.len(), 1);
    assert_eq!(
        evidence(&triggers[0]),
        (
            "numbers-to-finder",
            "P-104",
            ["live-loop-handoff:3", "live-loop-handoff:6"]
        )
    );
    let facts: Vec<_> = triggers[0]
        .facts
        .iter()
        .map(|fact| fact.value.clone())
        .collect();
    assert!(
        facts
            .iter()
            .all(|value| *value == Some(SignalValue::Text("P-104".into()))),
        "{facts:?}"
    );
    let mut office = handoff_office();
    assert!(coordinator.observe(triggers[0].clone()));
    office.front("Finder");
    assert!(
        offered(&mut coordinator, &mut office, 1_550)
            .await
            .is_none()
    );
    assert_eq!(coordinator.waiting(), Some("Numbers"));

    office.front("Numbers");
    let offer = offered(&mut coordinator, &mut office, 1_700).await.unwrap();
    let shown = serde_json::to_string(offer.changes()).unwrap();
    assert!(
        shown.contains("P-104") && !shown.contains("P-105"),
        "{shown}"
    );
    assert_eq!(offer.changes().len(), 2);
    assert!(office.log().is_empty());

    let (returned, _) = handoff(8);
    assert_eq!(
        evidence(&returned[1]),
        (
            "finder-to-numbers",
            "P-104",
            ["live-loop-handoff:6", "live-loop-handoff:8"]
        )
    );
    assert!(coordinator.observe(returned[1].clone()));
    assert!(
        offered(&mut coordinator, &mut office, 1_800)
            .await
            .is_none()
    );
}

#[tokio::test]
async fn the_recorded_handoff_does_not_renew_its_deadline_on_return() {
    let (triggers, mut coordinator) = handoff(6);
    let deadline = triggers[0].candidate.expires_at_ms;
    let mut office = handoff_office();
    coordinator.observe(triggers[0].clone());
    office.front("Finder");
    assert!(
        offered(&mut coordinator, &mut office, 1_550)
            .await
            .is_none()
    );

    office.front("Numbers");
    assert!(
        offered(&mut coordinator, &mut office, deadline + 1)
            .await
            .is_none()
    );
    assert!(office.log().is_empty());
}

#[tokio::test]
async fn a_late_first_decision_cannot_surface_after_the_second_request_matches() {
    let (all, mut coordinator) = handoff(12);
    let seen: Vec<_> = all.iter().map(evidence).collect();
    assert_eq!(
        seen,
        [
            (
                "numbers-to-finder",
                "P-104",
                ["live-loop-handoff:3", "live-loop-handoff:6"]
            ),
            (
                "finder-to-numbers",
                "P-104",
                ["live-loop-handoff:6", "live-loop-handoff:8"]
            ),
            (
                "numbers-to-finder",
                "P-105",
                ["live-loop-handoff:9", "live-loop-handoff:12"]
            ),
        ]
    );
    let mut office = handoff_office();
    office.front("Numbers");
    coordinator.observe(all[0].clone());
    let ready = coordinator.due(&mut office, 1_700).unwrap();
    let late = Coordinator::decide(ready, None);
    assert!(coordinator.observe(all[1].clone()));
    assert!(coordinator.observe(all[2].clone()));
    let decided = late.await;
    assert!(settle(&mut coordinator, decided, &mut office, 2_150).is_none());
    assert!(office.log().is_empty());

    let offer = offered(&mut coordinator, &mut office, 2_200).await.unwrap();
    let shown = serde_json::to_string(offer.changes()).unwrap();
    assert!(
        shown.contains("P-105") && !shown.contains("P-104"),
        "{shown}"
    );
}

#[tokio::test]
async fn on_the_recorded_handoff_esc_and_a_changed_target_write_nothing_and_tab_verifies_both() {
    let (triggers, mut coordinator) = handoff(8);
    let mut office = handoff_office();
    office.front("Numbers");
    coordinator.observe(triggers[0].clone());
    let offer = offered(&mut coordinator, &mut office, 1_700).await.unwrap();
    offer.end(OfferExit::Dismissed);
    assert!(office.log().is_empty());

    let (triggers, mut coordinator) = handoff(8);
    coordinator.observe(triggers[0].clone());
    let offer = offered(&mut coordinator, &mut office, 1_700).await.unwrap();
    office.set("P-104", "Category", "Renewal");
    let (done, _) = tab(&mut coordinator, offer, &mut office);
    assert_eq!(done.err(), Some(Declined::Changed));
    assert!(office.log().is_empty());
    office.set("P-104", "Category", "New vendor");

    let (triggers, mut coordinator) = handoff(8);
    coordinator.observe(triggers[0].clone());
    let offer = offered(&mut coordinator, &mut office, 1_700).await.unwrap();
    let (done, _) = tab(&mut coordinator, offer, &mut office);
    let done = done.unwrap();
    assert!(verified(&done.applied));
    assert_eq!(done.receipt().title, "Both changes verified");
    assert_eq!(office.cell("P-104", "Queue"), "Vendor review");
    assert_eq!(office.files("Vendor review"), ["P-104.txt"]);
    assert_eq!(office.files(INTAKE), ["P-105.txt"]);
}
