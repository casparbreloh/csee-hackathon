#[path = "support/adapter.rs"]
mod adapter;

use adapter::Spoken;
use carry_agent::{
    Adapter, Applied, Change, Executed, OfferExit, Outcome, Target, Trace,
    live::{Coordinator, Declined, Desk, LiveConfig, Offered, RoutineTemplate},
    table::{Edit, Sheet, Table},
    text::Slot,
};
use carry_observation::{
    event_workflow::Workflow,
    live_source::{LiveSource, Trigger, WatchConfig},
    request_profiles::RequestProfiles,
};
use serde_json::json;
use std::{cell::RefCell, collections::BTreeMap, io::Cursor, path::Path, rc::Rc, time::Duration};

const WORKFLOW: &str = include_str!("../../../e2e/demo/live/purchase.json");
const ROUTINE: &str = include_str!("../../../e2e/demo/live/purchase.routine.json");
const BOOK: &str = include_str!("../../../e2e/demo/sample/Purchase requests.csv");
const OPEN: &str = include_str!("../../../e2e/demo/sample/open.tsv");
const TABLE: &str = "Purchase requests";
const INTAKE: &str = "Intake";
const FOLDERS: [&str; 5] = [
    "Vendor review",
    "Purchasing",
    "IT review",
    "Approval",
    "Archive",
];

struct Request {
    id: String,
    branch: String,
    category: String,
    size: String,
    queue: String,
    owner: String,
    folder: String,
}

fn open() -> Vec<Request> {
    OPEN.lines()
        .skip(1)
        .map(|line| {
            let cells = line.split('\t').collect::<Vec<_>>();
            Request {
                id: cells[0].into(),
                branch: cells[2].into(),
                category: cells[3].into(),
                size: cells[4].into(),
                queue: cells[5].into(),
                owner: cells[6].into(),
                folder: cells[7].into(),
            }
        })
        .collect()
}

fn request(id: &str) -> Request {
    open().into_iter().find(|r| r.id == id).unwrap()
}

#[derive(Default)]
struct Office {
    front: String,
    grid: Vec<Vec<String>>,
    folders: BTreeMap<String, Vec<String>>,
    writes: usize,
}

#[derive(Clone)]
struct Shared(Rc<RefCell<Office>>);

fn office() -> Shared {
    let grid = BOOK
        .lines()
        .map(|line| line.split(',').map(str::to_owned).collect())
        .collect::<Vec<Vec<String>>>();
    let mut folders = BTreeMap::new();
    folders.insert(
        INTAKE.to_owned(),
        open().iter().map(|r| format!("{}.txt", r.id)).collect(),
    );
    for folder in FOLDERS {
        folders.insert(folder.to_owned(), Vec::new());
    }
    Shared(Rc::new(RefCell::new(Office {
        grid,
        folders,
        ..Office::default()
    })))
}

impl Shared {
    fn column(&self, name: &str) -> usize {
        self.0.borrow().grid[0]
            .iter()
            .position(|c| c == name)
            .unwrap()
    }

    fn cell(&self, row: &str, column: &str) -> String {
        let at = self.column(column);
        let office = self.0.borrow();
        office.grid.iter().find(|r| r[0] == row).unwrap()[at].clone()
    }

    fn set(&self, row: &str, column: &str, value: &str) {
        let at = self.column(column);
        let mut office = self.0.borrow_mut();
        office.grid.iter_mut().find(|r| r[0] == row).unwrap()[at] = value.into();
    }

    fn decide(&self, request: &Request) {
        self.set(&request.id, "Category", &request.category);
        self.set(&request.id, "Size", &request.size);
    }

    fn front(&self, app: &str) {
        self.0.borrow_mut().front = app.into();
    }

    fn files(&self, folder: &str) -> Vec<String> {
        self.0.borrow().folders[folder].clone()
    }

    fn writes(&self) -> usize {
        self.0.borrow().writes
    }
}

impl Desk for Shared {
    type Error = String;

    fn frontmost(&mut self, app: &str) -> bool {
        self.0.borrow().front == app
    }

    fn table(&mut self, _app: &str, table: &str) -> Result<Vec<Vec<String>>, String> {
        (table == TABLE)
            .then(|| self.0.borrow().grid.clone())
            .ok_or_else(|| format!("no table {table}"))
    }

    fn fields(&mut self, _app: &str) -> Result<Vec<Slot>, String> {
        Err("no form".into())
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

    fn write(&mut self, _table: &str, edits: &[Edit]) -> Result<bool, String> {
        let mut office = self.0.0.borrow_mut();
        if edits
            .iter()
            .any(|edit| office.grid[edit.row][edit.column] != edit.before)
        {
            return Ok(false);
        }
        for edit in edits {
            office.grid[edit.row][edit.column] = edit.value.clone();
        }
        office.writes += 1;
        Ok(true)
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
        office.writes += 1;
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
            Target::File { .. } => Box::new(Folders(office.clone())),
            Target::Text { .. } => return Err("no text adapter".into()),
        })
    }
}

fn handoff(item: &str, at_ms: u64) -> Trigger {
    let line = |sequence: u64, app: &str, value: &str| {
        let event = format!("demo-{sequence}");
        json!({
            "event": {"schema_version": 1, "session_id": "demo-session", "sequence": sequence,
                "event_id": event, "observed_at_ms": at_ms + sequence},
            "signals": [{
                "name": format!("{}.request_id", app.to_lowercase()),
                "value": value,
                "source_app": {"pid": 40, "bundle_id": format!("com.example.{}", app.to_lowercase()), "name": app},
                "observation_id": event,
                "observed_at_ms": at_ms + sequence,
            }],
        })
        .to_string()
    };
    let lines = [line(1, "Numbers", item), line(2, "Finder", item)].join("\n");
    let config = WatchConfig::new(RequestProfiles::default())
        .with_workflow(Workflow::from_json(WORKFLOW).unwrap());
    let source = LiveSource::replay_signals(config, Cursor::new(lines), Duration::ZERO);
    source.wait(Duration::from_secs(5));
    let mut triggers = std::iter::from_fn(|| source.try_recv()).collect::<Vec<_>>();
    assert_eq!(triggers.len(), 1, "one trigger for {item}");
    triggers.remove(0)
}

fn coordinator() -> Coordinator {
    Coordinator::new(vec![
        RoutineTemplate::from_json(ROUTINE.as_bytes()).unwrap(),
    ])
}

async fn offered(
    coordinator: &mut Coordinator,
    office: &mut Shared,
    item: &str,
    at_ms: u64,
) -> Option<Offered> {
    assert!(coordinator.observe(handoff(item, at_ms)));
    office.front("Finder");
    if let Some(ready) = coordinator.due(office, at_ms + 10) {
        let decided = Coordinator::decide(ready, None).await;
        coordinator.settle(decided, office, |_| at_ms + 15);
    }
    office.front("Numbers");
    let ready = coordinator.due(office, at_ms + 20)?;
    let decided = Coordinator::decide(ready, None).await;
    let staged = coordinator.settle(decided, office, |_| at_ms + 30)?;
    coordinator.present(staged, office, |_| at_ms + 40)
}

fn tab(
    coordinator: &mut Coordinator,
    offer: Offered,
    office: &mut Shared,
) -> (Result<Executed<String>, Declined>, Trace) {
    let made = adapters(office);
    coordinator.accept(offer, office, |_| 0, made)
}

fn verified(applied: &[Applied<String>]) -> bool {
    !applied.is_empty()
        && applied
            .iter()
            .all(|step| matches!(step, Applied::Outcome(Outcome::Verified)))
}

type Cells = Vec<(String, String)>;
type Move = Option<(String, String, String)>;

fn planned(offer: &Offered) -> (Cells, Move) {
    let mut cells = Vec::new();
    let mut file = None;
    for change in offer.changes() {
        match &change.target {
            Target::Cells { values, .. } => {
                cells.extend(values.iter().map(|c| (c.column.clone(), c.value.clone())));
            }
            Target::File { name, from, to } => {
                file = Some((name.clone(), from.clone(), to.clone()))
            }
            Target::Text { .. } => panic!("the demo offers no text"),
        }
    }
    (cells, file)
}

#[test]
fn the_demo_config_loads_with_one_workflow() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../e2e/demo/live/demo.json");
    let config = LiveConfig::load(&path).unwrap();
    assert_eq!(config.workflow_ids(), ["demo-purchase"]);
}

#[test]
fn the_combined_shell_loads_both_workflows_without_global_field_capture() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../e2e/demo/live/combined.json");
    let config = LiveConfig::load(&path).unwrap();
    assert_eq!(
        config.workflow_ids(),
        ["demo-purchase", "inventory-recount"]
    );
    assert!(!config.learns());
}

#[test]
fn the_sample_has_forty_completed_requests_eight_per_branch_and_eight_open() {
    let open = open();
    assert_eq!(open.len(), 8);
    assert_eq!(open.iter().filter(|r| r.branch == "conflict").count(), 2);
    let office = office();
    let completed = office.0.borrow().grid[1..]
        .iter()
        .filter(|row| !row[5].is_empty())
        .map(|row| row[5].clone())
        .collect::<Vec<_>>();
    assert_eq!(completed.len(), 40);
    for queue in [
        "Vendor review",
        "Purchasing",
        "IT review",
        "Approval",
        "Done",
    ] {
        assert_eq!(
            completed.iter().filter(|q| *q == queue).count(),
            8,
            "{queue}"
        );
    }
}

#[tokio::test]
async fn each_branch_is_offered_after_category_and_size_and_tab_verifies() {
    let mut office = office();
    let mut coordinator = coordinator();
    let mut at_ms = 10_000;
    for branch in ["A", "B", "C", "D", "E"] {
        let request = open().into_iter().find(|r| r.branch == branch).unwrap();
        office.decide(&request);
        at_ms += 10_000;
        let offer = offered(&mut coordinator, &mut office, &request.id, at_ms)
            .await
            .unwrap_or_else(|| panic!("an offer for branch {branch}"));
        let (cells, file) = planned(&offer);
        assert_eq!(
            cells,
            [
                ("Queue".into(), request.queue.clone()),
                ("Owner".into(), request.owner.clone()),
                ("Folder".into(), request.folder.clone()),
            ],
            "branch {branch}"
        );
        assert_eq!(
            file,
            Some((
                format!("{}.txt", request.id),
                INTAKE.into(),
                request.folder.clone()
            ))
        );
        let (done, _) = tab(&mut coordinator, offer, &mut office);
        assert!(verified(&done.unwrap().applied), "branch {branch}");
        assert_eq!(office.cell(&request.id, "Queue"), request.queue);
        assert_eq!(office.cell(&request.id, "Owner"), request.owner);
        assert!(
            office
                .files(&request.folder)
                .contains(&format!("{}.txt", request.id))
        );
    }
}

#[tokio::test]
async fn the_prefix_stays_quiet_until_category_and_size_are_set() {
    let mut office = office();
    let mut coordinator = coordinator();
    let request = request("P-241");
    assert!(
        offered(&mut coordinator, &mut office, &request.id, 10_000)
            .await
            .is_none()
    );
    office.set(&request.id, "Category", &request.category);
    assert!(
        offered(&mut coordinator, &mut office, &request.id, 20_000)
            .await
            .is_none()
    );
    office.set(&request.id, "Size", &request.size);
    assert!(
        offered(&mut coordinator, &mut office, &request.id, 30_000)
            .await
            .is_some()
    );
    assert_eq!(office.writes(), 0);
}

#[tokio::test]
async fn conflicting_category_and_size_offer_no_guess() {
    let mut office = office();
    let mut coordinator = coordinator();
    let conflicts = open()
        .into_iter()
        .filter(|r| r.branch == "conflict")
        .collect::<Vec<_>>();
    assert_eq!(conflicts.len(), 2);
    for (index, request) in conflicts.iter().enumerate() {
        office.decide(request);
        assert!(
            offered(
                &mut coordinator,
                &mut office,
                &request.id,
                10_000 * (index as u64 + 1)
            )
            .await
            .is_none(),
            "{} is a conflict",
            request.id
        );
    }
    assert_eq!(office.writes(), 0);
    assert_eq!(office.files(INTAKE).len(), 8);
}

#[tokio::test]
async fn escape_writes_nothing() {
    let mut office = office();
    let mut coordinator = coordinator();
    let request = request("P-248");
    office.decide(&request);
    let offer = offered(&mut coordinator, &mut office, &request.id, 10_000)
        .await
        .unwrap();
    coordinator.end(offer, OfferExit::Dismissed);
    assert_eq!(office.writes(), 0);
    assert_eq!(office.cell(&request.id, "Queue"), "");
    assert!(office.files(INTAKE).contains(&"P-248.txt".to_owned()));
}
