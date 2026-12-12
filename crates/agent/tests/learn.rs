#[path = "support/adapter.rs"]
mod adapter;

use adapter::Spoken;
use axum::{Json, Router, http::StatusCode, routing::post};
use carry_agent::{
    Adapter, Applied, Cell, Change, Executed, Field, Langfuse, Matcher, OfferExit, Outcome, Target,
    Trace,
    learn::{History, ItemKey, Landing, ObservedEdit, Place},
    live::{Coordinator, Declined, Desk, Offered},
    table::{Edit, Sheet, Table},
    text::{Form, Slot, Text},
};
use serde_json::{Value, json};
use std::{
    cell::RefCell,
    collections::BTreeMap,
    rc::Rc,
    sync::{Arc, Mutex},
};
use tokio::net::TcpListener;

const LEDGER: &str = "Ledger";
const REPAIRS: &str = "Repairs";
const FORMS: &str = "Intake Forms";
const FINDER: &str = "Finder";
const INBOX: &str = "Scans/Inbox";
const FILED: &str = "Scans/Filed";
const SESSION: &str = "bench-session-4";

#[derive(Default)]
struct Bench {
    front: String,
    tables: BTreeMap<String, Vec<Vec<String>>>,
    fields: Vec<(String, String)>,
    folders: BTreeMap<String, Vec<String>>,
    log: Vec<String>,
    reads: usize,
}

#[derive(Clone)]
struct Shared(Rc<RefCell<Bench>>);

impl Shared {
    fn front(&self, app: &str) {
        self.0.borrow_mut().front = app.into();
    }

    fn cell(&self, row: &str, column: &str) -> String {
        let bench = self.0.borrow();
        let grid = &bench.tables[REPAIRS];
        let at = grid[0].iter().position(|name| name == column).unwrap();
        grid.iter().find(|cells| cells[0] == row).unwrap()[at].clone()
    }

    fn set(&self, row: &str, column: &str, value: &str) {
        let mut bench = self.0.borrow_mut();
        let grid = bench.tables.get_mut(REPAIRS).unwrap();
        let at = grid[0].iter().position(|name| name == column).unwrap();
        grid.iter_mut().find(|cells| cells[0] == row).unwrap()[at] = value.into();
    }

    fn field(&self, label: &str) -> String {
        let bench = self.0.borrow();
        bench
            .fields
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

fn bench() -> Shared {
    let rows = [
        ["Ticket", "Device", "Bench", "Status", "Shelf"],
        ["R-1", "Kettle", "B2", "Triaged", "B2"],
        ["R-2", "Toaster", "B5", "Triaged", "B5"],
        ["R-3", "Lamp", "B7", "New", ""],
        ["R-4", "Radio", "B2", "New", ""],
    ];
    let grid = rows
        .iter()
        .map(|row| row.iter().map(|cell| (*cell).to_owned()).collect())
        .collect();
    let mut bench = Bench::default();
    bench.tables.insert(REPAIRS.into(), grid);
    bench.fields = vec![
        ("Name".into(), "Ola Berg".into()),
        ("Status".into(), String::new()),
        ("Reviewer".into(), String::new()),
    ];
    bench.folders.insert(
        INBOX.into(),
        vec!["Scan-03.pdf".into(), "Scan-04.pdf".into()],
    );
    bench.folders.insert(
        FILED.into(),
        vec!["Scan-01.pdf".into(), "Scan-02.pdf".into()],
    );
    Shared(Rc::new(RefCell::new(bench)))
}

impl Desk for Shared {
    type Error = String;

    fn frontmost(&mut self, app: &str) -> bool {
        self.0.borrow().front == app
    }

    fn table(&mut self, _app: &str, table: &str) -> Result<Vec<Vec<String>>, String> {
        let mut bench = self.0.borrow_mut();
        bench.reads += 1;
        bench
            .tables
            .get(table)
            .cloned()
            .ok_or_else(|| format!("no table {table}"))
    }

    fn fields(&mut self, _app: &str) -> Result<Vec<Slot>, String> {
        let mut bench = self.0.borrow_mut();
        bench.reads += 1;
        Ok(bench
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
        let mut bench = self.0.borrow_mut();
        bench.reads += 1;
        bench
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
        Desk::table(&mut self.0, LEDGER, table)
    }

    fn write(&mut self, table: &str, edits: &[Edit]) -> Result<bool, String> {
        let mut bench = self.0.0.borrow_mut();
        let rows = bench.tables.get_mut(table).ok_or("no table")?;
        if edits
            .iter()
            .any(|edit| rows[edit.row][edit.column] != edit.before)
        {
            return Ok(false);
        }
        for edit in edits {
            rows[edit.row][edit.column] = edit.value.clone();
        }
        bench.log.push(format!("write {table}"));
        Ok(true)
    }
}

struct Fields(Shared);

impl Form for Fields {
    type Error = String;

    fn slots(&mut self) -> Result<Vec<Slot>, String> {
        Desk::fields(&mut self.0, FORMS)
    }

    fn write(&mut self, label: &str, value: &str) -> Result<(), String> {
        let mut bench = self.0.0.borrow_mut();
        let field = bench
            .fields
            .iter_mut()
            .find(|(name, _)| name == label)
            .ok_or("no field")?;
        field.1 = value.into();
        bench.log.push(format!("fill {label}"));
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
        let mut bench = self.0.0.borrow_mut();
        bench
            .folders
            .get_mut(from)
            .unwrap()
            .retain(|file| file != name);
        bench
            .folders
            .get_mut(to)
            .ok_or("no folder")?
            .push(name.clone());
        bench.log.push(format!("move {name}"));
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

fn adapters(bench: &Shared) -> impl FnMut(&Change) -> Made + use<> {
    let bench = bench.clone();
    move |change| {
        Ok(match change.target {
            Target::Cells { .. } => Box::new(Spoken(Table::new(Grid(bench.clone())))),
            Target::Text { .. } => Box::new(Spoken(Text::new(Fields(bench.clone())))),
            Target::File { .. } => Box::new(Folders(bench.clone())),
        })
    }
}

fn verified(applied: &[Applied<String>]) -> bool {
    !applied.is_empty()
        && applied
            .iter()
            .all(|step| matches!(step, Applied::Outcome(Outcome::Verified)))
}

fn cell(column: &str, before: &str, value: &str) -> Cell {
    Cell {
        column: column.into(),
        value: value.into(),
        before: Some(before.into()),
        guessed: false,
    }
}

fn row_edit(at_ms: u64, row: &str, cells: Vec<Cell>) -> ObservedEdit {
    ObservedEdit {
        at_ms,
        app: LEDGER.into(),
        item: ItemKey::from(row),
        target: Target::Cells {
            table: REPAIRS.into(),
            row: row.into(),
            values: cells,
        },
    }
}

fn triage(at_ms: u64, row: &str, bench: &str) -> ObservedEdit {
    row_edit(
        at_ms,
        row,
        vec![cell("Status", "New", "Triaged"), cell("Shelf", "", bench)],
    )
}

fn form_edit(at_ms: u64, form: &str, label: &str, value: &str) -> ObservedEdit {
    ObservedEdit {
        at_ms,
        app: FORMS.into(),
        item: ItemKey::from(form),
        target: Target::Text {
            fields: vec![Field {
                label: label.into(),
                value: value.into(),
                before: Some(String::new()),
                guessed: false,
            }],
        },
    }
}

fn file_edit(at_ms: u64, name: &str) -> ObservedEdit {
    ObservedEdit {
        at_ms,
        app: FINDER.into(),
        item: ItemKey::from(name.trim_end_matches(".pdf")),
        target: Target::File {
            name: name.into(),
            from: INBOX.into(),
            to: FILED.into(),
        },
    }
}

fn land(app: &str, place: Place, item: &str, at_ms: u64) -> Landing {
    Landing {
        app: app.into(),
        place,
        item: ItemKey::from(item),
        session_id: SESSION.into(),
        at_ms,
        expires_at_ms: at_ms + 30_000,
    }
}

fn on_row(item: &str, at_ms: u64) -> Landing {
    land(LEDGER, Place::Table(REPAIRS.into()), item, at_ms)
}

fn learned_rows(edits: impl IntoIterator<Item = ObservedEdit>) -> Coordinator {
    let mut coordinator = Coordinator::new(Vec::new());
    for edit in edits {
        assert!(coordinator.record(edit));
    }
    coordinator
}

async fn offered(
    coordinator: &mut Coordinator,
    bench: &mut Shared,
    now_ms: u64,
) -> Option<Offered> {
    let ready = coordinator.due(bench, now_ms)?;
    let decided = Coordinator::decide(ready, None).await;
    let staged = coordinator.settle(decided, bench, |_| now_ms)?;
    coordinator.present(staged, bench, |_| now_ms)
}

async fn decided_quietly(coordinator: &mut Coordinator, bench: &mut Shared, now_ms: u64) {
    let ready = coordinator
        .due(bench, now_ms)
        .expect("the routine is built and decided");
    let decided = Coordinator::decide(ready, None).await;
    assert!(coordinator.settle(decided, bench, |_| now_ms).is_none());
    assert!(
        coordinator.due(bench, now_ms + 100).is_none(),
        "a quiet decision is remembered"
    );
}

fn tab(
    coordinator: &mut Coordinator,
    offer: Offered,
    bench: &mut Shared,
) -> (Result<Executed<String>, Declined>, Trace) {
    let made = adapters(bench);
    coordinator.accept(offer, bench, |_| 3_200, made)
}

#[tokio::test]
async fn two_consistent_rows_then_the_third_row_is_offered_and_tab_verifies() {
    let mut bench = bench();
    bench.front(LEDGER);
    let mut coordinator = learned_rows([triage(1_000, "R-1", "B2"), triage(2_000, "R-2", "B5")]);

    assert!(coordinator.land(on_row("R-3", 3_000)));
    let offer = offered(&mut coordinator, &mut bench, 3_100).await.unwrap();
    assert_eq!(offer.app(), LEDGER);
    assert_eq!(offer.runs(), 2);
    assert_eq!(
        offer.changes()[0].target,
        Target::Cells {
            table: REPAIRS.into(),
            row: "R-3".into(),
            values: vec![cell("Shelf", "", "B7"), cell("Status", "New", "Triaged")],
        }
    );
    assert_eq!(offer.changes().len(), 1);

    let (done, _) = tab(&mut coordinator, offer, &mut bench);
    assert!(verified(&done.unwrap().applied));
    assert_eq!(bench.cell("R-3", "Status"), "Triaged");
    assert_eq!(bench.cell("R-3", "Shelf"), "B7");
    assert_eq!(bench.cell("R-4", "Shelf"), "");

    assert!(coordinator.land(on_row("R-3", 4_000)));
    assert!(offered(&mut coordinator, &mut bench, 4_100).await.is_none());
}

#[tokio::test]
async fn two_consistent_forms_then_the_third_form_is_offered_and_tab_verifies() {
    let mut bench = bench();
    bench.front(FORMS);
    let mut coordinator = learned_rows([
        form_edit(1_000, "Intake A-1", "Status", "Received"),
        form_edit(1_200, "Intake A-1", "Reviewer", "Desk Nine"),
        form_edit(2_000, "Intake A-2", "Reviewer", "Desk Nine"),
        form_edit(2_200, "Intake A-2", "Status", "Received"),
    ]);
    let labels = vec!["Name".into(), "Status".into(), "Reviewer".into()];

    assert!(coordinator.land(land(FORMS, Place::Form(labels), "Intake A-3", 3_000)));
    let offer = offered(&mut coordinator, &mut bench, 3_100).await.unwrap();
    assert_eq!(offer.runs(), 2);
    let Target::Text { fields } = &offer.changes()[0].target else {
        panic!("expected a text change");
    };
    let filled: Vec<_> = fields
        .iter()
        .map(|f| (f.label.as_str(), f.value.as_str()))
        .collect();
    assert_eq!(filled, [("Reviewer", "Desk Nine"), ("Status", "Received")]);

    let (done, _) = tab(&mut coordinator, offer, &mut bench);
    assert!(verified(&done.unwrap().applied));
    assert_eq!(bench.field("Status"), "Received");
    assert_eq!(bench.field("Reviewer"), "Desk Nine");
    assert_eq!(bench.field("Name"), "Ola Berg");
}

#[tokio::test]
async fn two_file_moves_then_the_third_file_is_offered_through_offer_routine() {
    let mut bench = bench();
    bench.front(FINDER);
    let mut history = History::default();
    assert!(history.record(file_edit(1_000, "Scan-01.pdf")));
    assert!(history.record(file_edit(2_000, "Scan-02.pdf")));

    let landing = land(FINDER, Place::Folder(INBOX.into()), "Scan-03", 3_000);
    let learned = history.learned(&landing).unwrap();
    let routine = learned.routine(&landing.item, SESSION, &mut bench).unwrap();
    let mut desk = bench.clone();
    let (result, _) = Trace::offer_routine(Matcher::Identity, routine, || {
        learned.routine(&landing.item, SESSION, &mut desk)
    })
    .await;
    let offer = result.unwrap().unwrap();
    assert_eq!(offer.runs(), 2);
    assert_eq!(
        offer.changes()[0].target,
        Target::File {
            name: "Scan-03.pdf".into(),
            from: INBOX.into(),
            to: FILED.into(),
        }
    );

    let current = learned.routine(&landing.item, SESSION, &mut bench).unwrap();
    let done = offer.accept(&current, adapters(&bench)).unwrap();
    assert!(verified(&done.applied));
    assert_eq!(bench.files(INBOX), ["Scan-04.pdf"]);
    assert!(bench.files(FILED).contains(&"Scan-03.pdf".to_owned()));
}

#[tokio::test]
async fn disagreeing_examples_stay_quiet() {
    let mut bench = bench();
    bench.front(LEDGER);
    let mut coordinator = learned_rows([
        row_edit(1_000, "R-1", vec![cell("Status", "New", "Triaged")]),
        row_edit(2_000, "R-2", vec![cell("Status", "New", "Closed")]),
    ]);

    assert!(coordinator.land(on_row("R-3", 3_000)));
    decided_quietly(&mut coordinator, &mut bench, 3_100).await;
    assert_eq!(bench.cell("R-3", "Status"), "New");
    assert!(bench.log().is_empty());
}

#[tokio::test]
async fn explanations_that_predict_different_values_stay_quiet() {
    let mut bench = bench();
    bench.front(LEDGER);
    bench.set("R-2", "Bench", "B2");
    bench.set("R-2", "Shelf", "B2");
    let mut coordinator = learned_rows([triage(1_000, "R-1", "B2"), triage(2_000, "R-2", "B2")]);

    assert!(coordinator.land(on_row("R-3", 3_000)));
    decided_quietly(&mut coordinator, &mut bench, 3_100).await;

    assert!(coordinator.land(on_row("R-4", 4_000)));
    let offer = offered(&mut coordinator, &mut bench, 4_100).await.unwrap();
    let Target::Cells { values, .. } = &offer.changes()[0].target else {
        panic!("expected cells");
    };
    assert_eq!(values[0], cell("Shelf", "", "B2"));
}

#[tokio::test]
async fn one_example_is_not_enough() {
    let mut bench = bench();
    bench.front(LEDGER);
    let mut coordinator = learned_rows([triage(1_000, "R-1", "B2")]);

    assert!(!coordinator.land(on_row("R-3", 3_000)));
    assert!(offered(&mut coordinator, &mut bench, 3_100).await.is_none());
    assert_eq!(bench.reads(), 0);
}

#[tokio::test]
async fn the_same_item_twice_counts_once() {
    let mut bench = bench();
    bench.front(LEDGER);
    let mut coordinator = learned_rows([
        row_edit(1_000, "R-1", vec![cell("Status", "New", "Triaged")]),
        row_edit(1_500, "R-1", vec![cell("Shelf", "", "B2")]),
        row_edit(2_000, "R-1", vec![cell("Status", "Triaged", "Triaged ")]),
        row_edit(2_500, "R-1", vec![cell("Status", "Triaged ", "Triaged")]),
    ]);

    assert!(!coordinator.land(on_row("R-3", 3_000)));
    assert_eq!(bench.reads(), 0);

    assert!(coordinator.record(triage(3_500, "R-2", "B5")));
    assert!(coordinator.land(on_row("R-3", 4_000)));
    let offer = offered(&mut coordinator, &mut bench, 4_100).await.unwrap();
    assert_eq!(offer.runs(), 2);
}

#[test]
fn a_reverted_value_is_not_part_of_the_example() {
    let mut history = History::default();
    assert!(history.record(triage(1_000, "R-1", "B2")));
    assert!(history.record(triage(2_000, "R-2", "B5")));
    assert!(history.record(row_edit(2_500, "R-2", vec![cell("Shelf", "B5", "")])));
    assert!(history.learned(&on_row("R-3", 3_000)).is_none());
}

#[tokio::test]
async fn an_item_the_user_already_filled_stays_quiet() {
    let mut bench = bench();
    bench.front(LEDGER);
    bench.set("R-3", "Status", "Triaged");
    bench.set("R-3", "Shelf", "B7");
    let mut coordinator = learned_rows([triage(1_000, "R-1", "B2"), triage(2_000, "R-2", "B5")]);

    assert!(!coordinator.land(on_row("R-1", 3_000)));
    assert!(coordinator.land(on_row("R-3", 3_000)));
    decided_quietly(&mut coordinator, &mut bench, 3_100).await;
    assert!(bench.log().is_empty());
}

#[tokio::test]
async fn expiry_during_the_last_read_blocks_both_learned_cells() {
    let mut bench = bench();
    bench.front(LEDGER);
    let mut coordinator = learned_rows([triage(1_000, "R-1", "B2"), triage(2_000, "R-2", "B5")]);
    let landing = on_row("R-3", 3_000);
    let deadline = landing.expires_at_ms;
    assert!(coordinator.land(landing));
    let ready = coordinator.due(&mut bench, 3_100).unwrap();
    let decision = Coordinator::decide(ready, None).await;
    let staged = coordinator.settle(decision, &mut bench, |_| 3_100).unwrap();
    staged.placement_grid(&mut Grid(bench.clone())).unwrap();
    let offer = coordinator.present(staged, &mut bench, |_| 3_100).unwrap();
    let clock = bench.clone();
    let last_read = clock.reads() + 3;
    let (done, _) = coordinator.accept(
        offer,
        &mut bench,
        |_| deadline + u64::from(clock.reads() >= last_read),
        adapters(&clock),
    );
    assert!(bench.log().is_empty());
    assert_eq!(bench.cell("R-3", "Status"), "New");
    assert_eq!(bench.cell("R-3", "Shelf"), "");
    assert_eq!(
        done.unwrap().applied,
        [Applied::Outcome(Outcome::ContextChanged)]
    );
}

#[tokio::test]
async fn a_stale_read_at_tab_writes_nothing() {
    let mut bench = bench();
    bench.front(LEDGER);
    let mut coordinator = learned_rows([triage(1_000, "R-1", "B2"), triage(2_000, "R-2", "B5")]);

    assert!(coordinator.land(on_row("R-3", 3_000)));
    let offer = offered(&mut coordinator, &mut bench, 3_100).await.unwrap();
    bench.set("R-3", "Bench", "B9");
    let (done, _) = tab(&mut coordinator, offer, &mut bench);
    assert_eq!(done.err(), Some(Declined::Changed));
    assert!(bench.log().is_empty());
    assert_eq!(bench.cell("R-3", "Status"), "New");
    assert_eq!(bench.cell("R-3", "Shelf"), "");
}

#[test]
fn edits_that_name_another_item_are_rejected_and_history_is_bounded() {
    let mut history = History::default();
    let mut forged = triage(1_000, "R-1", "B2");
    forged.item = ItemKey::from("R-2");
    assert!(!history.record(forged));
    let mut renamed = file_edit(1_000, "Scan-01.pdf");
    renamed.item = ItemKey::from("Scan-09");
    assert!(!history.record(renamed));
    assert!(history.is_empty());

    assert!(history.record(triage(1_000, "R-1", "B2")));
    assert!(history.record(triage(2_000, "R-2", "B5")));
    assert!(history.learned(&on_row("R-3", 3_000)).is_some());
    for n in 0..History::CAPACITY {
        assert!(history.record(form_edit(
            4_000 + n as u64,
            &format!("Form {n}"),
            "Note",
            "Seen"
        )));
    }
    assert_eq!(history.len(), History::CAPACITY);
    assert!(history.learned(&on_row("R-3", 9_000)).is_none());
    history.clear();
    assert!(history.is_empty());
}

async fn langfuse_body(trace: &Trace) -> String {
    let bodies = Arc::new(Mutex::new(String::new()));
    let spans = Arc::clone(&bodies);
    let scores = Arc::clone(&bodies);
    let router = Router::new()
        .route(
            "/api/public/otel/v1/traces",
            post(move |Json(body): Json<Value>| async move {
                spans.lock().unwrap().push_str(&body.to_string());
                Json(json!({}))
            }),
        )
        .route(
            "/api/public/scores",
            post(move |Json(body): Json<Value>| async move {
                scores.lock().unwrap().push_str(&body.to_string());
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

#[tokio::test]
async fn learned_values_never_reach_langfuse() {
    let mut bench = bench();
    bench.front(LEDGER);
    let mut coordinator = learned_rows([triage(1_000, "R-1", "B2"), triage(2_000, "R-2", "B5")]);
    assert!(coordinator.land(on_row("R-3", 3_000)));
    let offer = offered(&mut coordinator, &mut bench, 3_100).await.unwrap();
    let trace_id = offer.trace_id().to_owned();
    let (done, trace) = tab(&mut coordinator, offer, &mut bench);
    assert!(verified(&done.unwrap().applied));
    let evidence = coordinator.evidence(&trace_id).unwrap();
    assert_eq!(evidence.session_id, SESSION);
    assert_eq!(evidence.evidence_event_ids, ["R-1", "R-2"]);

    let exported = langfuse_body(&trace).await;
    assert!(exported.contains("cells"), "{exported}");
    for secret in [
        "R-1", "R-2", "R-3", "B2", "B5", "B7", "Triaged", "Kettle", "Lamp", "Shelf", "Status",
        REPAIRS, SESSION,
    ] {
        assert!(!exported.contains(secret), "{secret} reached Langfuse");
    }

    assert!(coordinator.land(on_row("R-4", 5_000)));
    let offer = offered(&mut coordinator, &mut bench, 5_100).await.unwrap();
    let exported = langfuse_body(&offer.end(OfferExit::Dismissed)).await;
    for secret in ["R-4", "Radio", "B2", "Triaged", REPAIRS, SESSION] {
        assert!(!exported.contains(secret), "{secret} reached Langfuse");
    }
    assert_eq!(bench.log(), ["write Repairs"]);
}
