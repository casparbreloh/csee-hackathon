use axum::{Json, Router, http::StatusCode, routing::post};
use carry_agent::{
    Adapter, Applied, Change, Langfuse, Matcher, OfferExit, Outcome, Routine, RoutineCase,
    RoutineOffer, Target, Trace,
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

const CELLS: &str = include_str!("fixtures/routines/cells-offer.json");
const TEXT: &str = include_str!("fixtures/routines/text-offer.json");
const FILE: &str = include_str!("fixtures/routines/file-offer.json");
const COMPOUND: &str = include_str!("fixtures/routines/compound-offer.json");

fn routine(json: &str) -> Routine {
    RoutineCase::from_json(json.as_bytes()).unwrap().context
}

#[derive(Default)]
struct Desk {
    tables: BTreeMap<String, Vec<Vec<String>>>,
    fields: Vec<(String, String)>,
    folders: BTreeMap<String, Vec<String>>,
    log: Vec<String>,
}

type Shared = Rc<RefCell<Desk>>;

impl Desk {
    fn with_table(mut self, name: &str, rows: &[&[&str]]) -> Self {
        let rows = rows
            .iter()
            .map(|row| row.iter().map(|cell| (*cell).to_owned()).collect())
            .collect();
        self.tables.insert(name.into(), rows);
        self
    }

    fn with_field(mut self, label: &str, value: &str) -> Self {
        self.fields.push((label.into(), value.into()));
        self
    }

    fn with_folder(mut self, name: &str, files: &[&str]) -> Self {
        let files = files.iter().map(|file| (*file).to_owned()).collect();
        self.folders.insert(name.into(), files);
        self
    }

    fn shared(self) -> Shared {
        Rc::new(RefCell::new(self))
    }
}

struct Grid(Shared);

impl Sheet for Grid {
    type Error = String;

    fn grid(&mut self, table: &str) -> Result<Vec<Vec<String>>, String> {
        let desk = self.0.borrow();
        desk.tables
            .get(table)
            .cloned()
            .ok_or_else(|| format!("no table {table}"))
    }

    fn write(&mut self, table: &str, edits: &[Edit]) -> Result<bool, String> {
        let mut desk = self.0.borrow_mut();
        let rows = desk.tables.get_mut(table).ok_or("no table")?;
        if edits
            .iter()
            .any(|edit| rows[edit.row][edit.column] != edit.before)
        {
            return Ok(false);
        }
        for edit in edits {
            rows[edit.row][edit.column] = edit.value.clone();
        }
        desk.log.push(format!("write {table}"));
        Ok(true)
    }
}

struct Fields(Shared);

impl Form for Fields {
    type Error = String;

    fn slots(&mut self) -> Result<Vec<Slot>, String> {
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

    fn write(&mut self, label: &str, value: &str) -> Result<(), String> {
        let mut desk = self.0.borrow_mut();
        let field = desk
            .fields
            .iter_mut()
            .find(|(name, _)| name == label)
            .ok_or("no field")?;
        field.1 = value.into();
        desk.log.push(format!("fill {label}"));
        Ok(())
    }
}

struct Folders(Shared);

impl Folders {
    fn has(&self, folder: &str, name: &str) -> bool {
        self.0
            .borrow()
            .folders
            .get(folder)
            .is_some_and(|files| files.iter().any(|file| file == name))
    }

    fn movable(&self, change: &Change) -> Result<bool, String> {
        let Target::File { name, from, to } = &change.target else {
            return Err("not a file".into());
        };
        Ok(self.has(from, name) && !self.has(to, name))
    }
}

impl Adapter for Folders {
    type Error = String;

    fn current(&mut self, change: &Change) -> Result<bool, String> {
        self.movable(change)
    }

    fn apply(&mut self, change: &Change) -> Result<bool, String> {
        if !self.movable(change)? {
            return Ok(false);
        }
        let Target::File { name, from, to } = &change.target else {
            return Err("not a file".into());
        };
        let mut desk = self.0.borrow_mut();
        desk.folders
            .get_mut(from)
            .unwrap()
            .retain(|file| file != name);
        desk.folders
            .get_mut(to)
            .ok_or("no folder")?
            .push(name.clone());
        desk.log.push(format!("move {name}"));
        Ok(true)
    }

    fn holds(&mut self, change: &Change) -> Result<bool, String> {
        let Target::File { name, from, to } = &change.target else {
            return Err("not a file".into());
        };
        Ok(self.has(to, name) && !self.has(from, name))
    }
}

struct Erased<A>(A);

impl<A: Adapter> Adapter for Erased<A>
where
    A::Error: ToString,
{
    type Error = String;

    fn current(&mut self, change: &Change) -> Result<bool, String> {
        self.0.current(change).map_err(|e| e.to_string())
    }

    fn apply(&mut self, change: &Change) -> Result<bool, String> {
        self.0.apply(change).map_err(|e| e.to_string())
    }

    fn holds(&mut self, change: &Change) -> Result<bool, String> {
        self.0.holds(change).map_err(|e| e.to_string())
    }
}

type Made = Result<Box<dyn Adapter<Error = String>>, String>;

fn by_kind(desk: &Shared) -> impl FnMut(&Change) -> Made {
    let desk = desk.clone();
    move |change| {
        desk.borrow_mut()
            .log
            .push(format!("adapter {}", change.target.kind()));
        Ok(match change.target {
            Target::Cells { .. } => Box::new(Erased(Table::new(Grid(desk.clone())))),
            Target::Text { .. } => Box::new(Erased(Text::new(Fields(desk.clone())))),
            Target::File { .. } => Box::new(Folders(desk.clone())),
        })
    }
}

async fn bound(json: &str) -> (Option<RoutineOffer>, Trace) {
    let (result, trace) =
        Trace::offer_routine(Matcher::Identity, routine(json), || Some(routine(json))).await;
    (result.unwrap(), trace)
}

fn returns() -> Shared {
    Desk::default()
        .with_table(
            "Returns",
            &[
                &["Item", "Queue"],
                &["Book-26", "Repair"],
                &["Book-38", "Triage"],
            ],
        )
        .shared()
}

fn kiln() -> Shared {
    Desk::default().with_field("Reminder", "").shared()
}

fn soundbox() -> Shared {
    Desk::default()
        .with_folder("Imports", &["Take-23.wav"])
        .with_folder("Voices", &[])
        .with_folder("Ambience", &[])
        .shared()
}

fn photo_lab() -> Shared {
    Desk::default()
        .with_table("Prints", &[&["Job", "Bin"], &["Print-67", ""]])
        .with_field("Code", "")
        .shared()
}

fn verified(applied: &[Applied<String>]) -> bool {
    applied
        .iter()
        .all(|step| matches!(step, Applied::Outcome(Outcome::Verified)))
}

#[tokio::test]
async fn tab_applies_and_verifies_each_routine_kind_through_its_own_adapter() {
    let cases: [(&str, Shared, &str); 4] = [
        (CELLS, returns(), "Verified in Stacks"),
        (TEXT, kiln(), "Verified in Kiln"),
        (FILE, soundbox(), "Verified in Soundbox"),
        (COMPOUND, photo_lab(), "Both changes verified"),
    ];
    for (json, desk, title) in cases {
        let (offer, _) = bound(json).await;
        let offer = offer.expect("a bound offer");
        let shown = offer.changes().to_vec();
        let done = offer
            .accept(&routine(json), by_kind(&desk))
            .expect("fresh at Tab");
        assert_eq!(done.changes, shown);
        assert!(verified(&done.applied), "{title}");
        assert_eq!(done.receipt().title, title);
        assert!(done.receipt().verified);
    }
}

#[tokio::test]
async fn accepted_values_are_read_back_from_the_apps() {
    let desk = returns();
    let (offer, _) = bound(CELLS).await;
    offer.unwrap().accept(&routine(CELLS), by_kind(&desk));
    assert_eq!(desk.borrow().tables["Returns"][2], ["Book-38", "Repair"]);

    let desk = kiln();
    let (offer, _) = bound(TEXT).await;
    offer.unwrap().accept(&routine(TEXT), by_kind(&desk));
    assert_eq!(
        desk.borrow().fields,
        [(
            "Reminder".to_owned(),
            "Bring your bisque pieces.".to_owned()
        )]
    );

    let desk = soundbox();
    let (offer, _) = bound(FILE).await;
    offer.unwrap().accept(&routine(FILE), by_kind(&desk));
    assert_eq!(desk.borrow().folders["Voices"], ["Take-23.wav"]);
    assert!(desk.borrow().folders["Imports"].is_empty());
}

#[tokio::test]
async fn escape_never_builds_an_adapter_or_writes() {
    for (json, desk) in [(CELLS, returns()), (TEXT, kiln()), (FILE, soundbox())] {
        let before = format!("{:?}", desk.borrow().tables);
        let (offer, _) = bound(json).await;
        offer.unwrap().end(OfferExit::Dismissed);
        assert!(desk.borrow().log.is_empty());
        assert_eq!(format!("{:?}", desk.borrow().tables), before);
    }
}

#[tokio::test]
async fn a_snapshot_that_changed_before_tab_writes_nothing() {
    let stale = [
        (
            CELLS,
            CELLS.replace("Returns desk", "Front desk"),
            returns(),
        ),
        (
            TEXT,
            TEXT.replace("Studio calendar", "Studio archive"),
            kiln(),
        ),
        (
            FILE,
            FILE.replace("[\"Ambience\",\"Voices\"]", "[\"Ambience\"]"),
            soundbox(),
        ),
        (COMPOUND, COMPOUND.replace("KL84", "KL85"), photo_lab()),
    ];
    for (json, changed, desk) in stale {
        assert_ne!(json, changed);
        let (offer, _) = bound(json).await;
        let offer = offer.unwrap();
        assert!(offer.accept(&routine(&changed), by_kind(&desk)).is_none());
        assert!(desk.borrow().log.is_empty(), "{:?}", desk.borrow().log);
    }
}

#[tokio::test]
async fn a_snapshot_that_changed_before_presentation_yields_no_offer() {
    for (json, changed) in [
        (CELLS, CELLS.replace("Returns desk", "Front desk")),
        (TEXT, TEXT.replace("Studio calendar", "Studio archive")),
    ] {
        let (result, _) =
            Trace::offer_routine(Matcher::Identity, routine(json), || Some(routine(&changed)))
                .await;
        assert!(result.unwrap().is_none());
        let (result, _) = Trace::offer_routine(Matcher::Identity, routine(json), || None).await;
        assert!(result.unwrap().is_none());
    }
}

#[tokio::test]
async fn quiet_twins_and_ambiguous_examples_offer_nothing_and_skip_the_reread() {
    let ambiguous = CELLS.replace("\"Missing pages\"", "\"Split spine\"");
    for json in [
        include_str!("fixtures/routines/cells-wait.json"),
        include_str!("fixtures/routines/text-wait.json"),
        include_str!("fixtures/routines/file-wait.json"),
        include_str!("fixtures/routines/compound-wait.json"),
        ambiguous.as_str(),
    ] {
        let mut reread = false;
        let (result, _) = Trace::offer_routine(Matcher::Identity, routine(json), || {
            reread = true;
            Some(routine(json))
        })
        .await;
        assert!(result.unwrap().is_none());
        assert!(!reread);
    }
}

#[tokio::test]
async fn an_app_edited_behind_a_fresh_snapshot_is_caught_before_any_write() {
    let desk = returns();
    desk.borrow_mut().tables.get_mut("Returns").unwrap()[2][1] = "Lost".into();
    let (offer, _) = bound(CELLS).await;
    let done = offer
        .unwrap()
        .accept(&routine(CELLS), by_kind(&desk))
        .unwrap();
    assert_eq!(done.applied, [Applied::Outcome(Outcome::ContextChanged)]);
    assert_eq!(done.receipt().title, "Something changed. Nothing was done.");
    assert_eq!(desk.borrow().log, ["adapter cells"]);
}

#[tokio::test]
async fn a_kind_without_an_adapter_stops_every_change_before_writing() {
    let desk = photo_lab();
    let (offer, _) = bound(COMPOUND).await;
    let mut cells = by_kind(&desk);
    let done = offer
        .unwrap()
        .accept(&routine(COMPOUND), |change: &Change| match change.target {
            Target::Text { .. } => Err("No adapter fills text in Labels".to_owned()),
            _ => cells(change),
        })
        .unwrap();
    assert!(matches!(
        done.applied.as_slice(),
        [Applied::Skipped, Applied::Failed(_)] | [Applied::Outcome(_), Applied::Failed(_)]
    ));
    assert!(!done.receipt().verified);
    assert!(
        !desk
            .borrow()
            .log
            .iter()
            .any(|line| line.starts_with("write"))
    );
    assert_eq!(desk.borrow().tables["Prints"][1], ["Print-67", ""]);
}

async fn collector(scores: Arc<Mutex<Vec<Value>>>, bodies: Arc<Mutex<String>>) -> Langfuse {
    let router = Router::new()
        .route(
            "/api/public/otel/v1/traces",
            post(move |Json(body): Json<Value>| async move {
                bodies.lock().unwrap().push_str(&body.to_string());
                Json(json!({}))
            }),
        )
        .route(
            "/api/public/scores",
            post(move |Json(batch): Json<Vec<Value>>| async move {
                scores.lock().unwrap().extend(batch);
                StatusCode::ACCEPTED
            }),
        );
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    Langfuse::new(&url, "pk".into(), "sk".into()).unwrap()
}

async fn exported(trace: &Trace) -> (BTreeMap<String, f64>, String) {
    let scores = Arc::default();
    let bodies = Arc::default();
    collector(Arc::clone(&scores), Arc::clone(&bodies))
        .await
        .export(trace, None, &[])
        .await
        .unwrap();
    let scores = scores
        .lock()
        .unwrap()
        .iter()
        .map(|s| {
            (
                s["name"].as_str().unwrap().to_owned(),
                s["value"].as_f64().unwrap(),
            )
        })
        .collect();
    let body = bodies.lock().unwrap().clone();
    (scores, body)
}

#[tokio::test]
async fn feedback_is_scored_without_exporting_items_values_or_sessions() {
    let score = |pairs: &[(&str, f64)]| {
        pairs
            .iter()
            .map(|(name, value)| ((*name).to_owned(), *value))
            .collect::<BTreeMap<_, _>>()
    };

    let desk = returns();
    let (offer, trace) = bound(CELLS).await;
    offer.unwrap().accept(&routine(CELLS), by_kind(&desk));
    let (scores, body) = exported(&trace).await;
    assert_eq!(
        scores,
        score(&[
            ("accepted", 1.),
            ("verified_completion", 1.),
            ("context_changed", 0.)
        ])
    );
    assert!(body.contains("move-and-verify"));
    for private in [
        "Book-38", "Book-26", "Repair", "Triage", "Returns", "Stacks",
    ] {
        assert!(!body.contains(private), "{private} leaked");
    }

    let (offer, trace) = bound(TEXT).await;
    offer.unwrap().end(OfferExit::Dismissed);
    let (scores, body) = exported(&trace).await;
    assert_eq!(scores, score(&[("accepted", 0.)]));
    assert!(!body.contains("move-and-verify"));
    for private in [
        "Class-31",
        "Bring your bisque pieces.",
        "Studio calendar",
        "Kiln",
    ] {
        assert!(!body.contains(private), "{private} leaked");
    }

    let (offer, trace) = bound(FILE).await;
    let changed = FILE.replace("Audio ingest", "Audio export");
    assert!(
        offer
            .unwrap()
            .accept(&routine(&changed), by_kind(&soundbox()))
            .is_none()
    );
    let (scores, body) = exported(&trace).await;
    assert_eq!(
        scores,
        score(&[
            ("accepted", 1.),
            ("verified_completion", 0.),
            ("context_changed", 1.)
        ])
    );
    assert!(!body.contains("move-and-verify"));
}

#[tokio::test]
async fn an_unpresented_preview_is_neither_an_offer_nor_a_dismissal() {
    for current in [
        None,
        Some(routine(&CELLS.replace("Returns desk", "Front desk"))),
    ] {
        let (result, trace) =
            Trace::offer_routine(Matcher::Identity, routine(CELLS), || current).await;
        assert!(result.unwrap().is_none());
        let (scores, body) = exported(&trace).await;
        assert!(scores.is_empty());
        assert!(body.contains("superseded"));
        assert!(!body.contains("Returns desk"));
    }
}

#[tokio::test]
async fn confirming_a_stale_prepared_routine_marks_its_trace_superseded() {
    let (result, mut trace) = Trace::prepare_routine(Matcher::Identity, routine(CELLS)).await;
    let prepared = result.unwrap().unwrap();
    let changed = routine(&CELLS.replace("Returns desk", "Front desk"));
    assert!(trace.confirm(prepared, changed).is_none());
    assert!(trace.superseded());
    let (scores, body) = exported(&trace).await;
    assert!(scores.is_empty());
    assert!(body.contains("superseded"));
    assert!(!body.contains("Returns desk"));
}
