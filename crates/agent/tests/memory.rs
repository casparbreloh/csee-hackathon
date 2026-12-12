#[path = "shared/mod.rs"]
mod shared;

use carry_agent::{
    Adapter, Applied, Cell, Change, Executed, Matcher, OfferExit, Outcome, Target, Trace,
    learn::{ItemKey, ObservedEdit},
    live::{Coordinator, Declined, Desk, Offered},
    memory::{Memory, Origin, Rule, When},
    request::{Focus, Request, Said, parse},
    table::{Edit, Sheet, Table},
    text::{Form, Slot, Text},
};
use carry_observation::changes::{ChangeApp, Presence, Spot};
use rig_core::providers::openai::OpenAIConfig;
use rig_http::test_utils::RecordingHttpClient;
use serde_json::{Value, json};
use shared::Spoken;
use std::{cell::RefCell, collections::BTreeMap, path::PathBuf, rc::Rc};

const TABLE: &str = "Lantern requests";
const SESSION: &str = "memory-session-1";
const NUMBERS: &str = "Numbers";
const FINDER: &str = "Finder";
const FORMS: &str = "Lantern forms";

#[derive(Default)]
struct Office {
    front: String,
    table: Vec<Vec<String>>,
    folders: BTreeMap<String, Vec<String>>,
    slots: Vec<Slot>,
    log: Vec<String>,
}

#[derive(Clone)]
struct Shared(Rc<RefCell<Office>>);

fn office() -> Shared {
    let rows = [
        ["Request", "Maker", "Category", "Queue"],
        ["L-500", "Moth & Wick", "New vendor", "Vendor review"],
        ["L-501", "Paper Heron", "New vendor", ""],
        ["L-502", "Quill Lane", "Renewal", ""],
        ["L-503", "Tallow Bay", "New vendor", ""],
        ["L-504", "Ember Row", "Renewal", ""],
        ["L-505", "Cinder Loft", "Repair", ""],
        ["L-506", "Lumen Dock", "New vendor", ""],
        ["L-507", "Wax Harbor", "New vendor", ""],
    ];
    let mut office = Office {
        front: NUMBERS.into(),
        table: rows
            .iter()
            .map(|row| row.iter().map(|cell| (*cell).to_owned()).collect())
            .collect(),
        ..Office::default()
    };
    office.folders.insert(
        "Intake".into(),
        vec!["L-501.txt".into(), "L-503.txt".into(), "L-505.txt".into()],
    );
    office.folders.insert("Vendor review".into(), Vec::new());
    office.folders.insert("Purchasing".into(), Vec::new());
    Shared(Rc::new(RefCell::new(office)))
}

impl Shared {
    fn cell(&self, row: &str, column: &str) -> String {
        let office = self.0.borrow();
        let at = office.table[0].iter().position(|c| c == column).unwrap();
        office.table.iter().find(|r| r[0] == row).unwrap()[at].clone()
    }

    fn set(&self, row: &str, column: &str, value: &str) {
        let mut office = self.0.borrow_mut();
        let at = office.table[0].iter().position(|c| c == column).unwrap();
        office.table.iter_mut().find(|r| r[0] == row).unwrap()[at] = value.into();
    }

    fn front(&self, app: &str) {
        self.0.borrow_mut().front = app.into();
    }

    fn files(&self, folder: &str) -> Vec<String> {
        self.0.borrow().folders[folder].clone()
    }

    fn log(&self) -> Vec<String> {
        self.0.borrow().log.clone()
    }
}

impl Desk for Shared {
    type Error = String;

    fn frontmost(&mut self, app: &str) -> bool {
        self.0.borrow().front == app
    }

    fn table(&mut self, _: &str, table: &str) -> Result<Vec<Vec<String>>, String> {
        (table == TABLE)
            .then(|| self.0.borrow().table.clone())
            .ok_or_else(|| "unreadable".to_owned())
    }

    fn fields(&mut self, _: &str) -> Result<Vec<Slot>, String> {
        Ok(self.0.borrow().slots.clone())
    }

    fn folder(&mut self, _: &str, folder: &str) -> Result<Vec<String>, String> {
        self.0
            .borrow()
            .folders
            .get(folder)
            .cloned()
            .ok_or_else(|| folder.to_owned())
    }

    fn folders(&mut self, _: &str, folder: &str) -> Result<Vec<String>, String> {
        Ok(if folder.is_empty() {
            self.0.borrow().folders.keys().cloned().collect()
        } else {
            Vec::new()
        })
    }
}

struct Grid(Shared);

impl Sheet for Grid {
    type Error = String;

    fn grid(&mut self, table: &str) -> Result<Vec<Vec<String>>, String> {
        Desk::table(&mut self.0, NUMBERS, table)
    }

    fn write(&mut self, _table: &str, edits: &[Edit]) -> Result<bool, String> {
        let mut office = self.0.0.borrow_mut();
        if edits
            .iter()
            .any(|edit| office.table[edit.row][edit.column] != edit.before)
        {
            return Ok(false);
        }
        for edit in edits {
            office.table[edit.row][edit.column] = edit.value.clone();
        }
        office.log.push(format!("write {}", edits[0].key));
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
        let mut office = self.0.0.borrow_mut();
        let slot = office.slots.iter_mut().find(|slot| slot.label == label);
        slot.ok_or("no field")?.value = value.into();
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
        Ok(match change.target {
            Target::Cells { .. } => Box::new(Spoken(Table::new(Grid(office.clone())))),
            Target::File { .. } => Box::new(Folders(office.clone())),
            Target::Text { .. } => Box::new(Spoken(Text::new(Fields(office.clone())))),
        })
    }
}

fn tab(
    coordinator: &mut Coordinator,
    offered: Offered,
    office: &mut Shared,
    now_ms: u64,
) -> (Result<Executed<String>, Declined>, Trace) {
    let made = adapters(office);
    coordinator.accept(offered, office, |_| now_ms, made)
}

fn verified(done: &Result<Executed<String>, Declined>) -> bool {
    done.as_ref().is_ok_and(|done| {
        !done.applied.is_empty()
            && done
                .applied
                .iter()
                .all(|step| matches!(step, Applied::Outcome(Outcome::Verified)))
    })
}

fn path() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Carry").join("memory.json");
    (dir, path)
}

fn carry(path: &PathBuf) -> Coordinator {
    Coordinator::new(Vec::new()).with_memory(Memory::open(path).unwrap())
}

fn rows(keys: &[&str], column: Option<&str>) -> Focus {
    Focus::Table {
        app: NUMBERS.into(),
        table: TABLE.into(),
        columns: ["Request", "Maker", "Category", "Queue"]
            .map(String::from)
            .to_vec(),
        rows: keys.iter().map(|key| (*key).to_owned()).collect(),
        column: column.map(str::to_owned),
    }
}

fn request(transcript: &str, focus: Focus, at_ms: u64) -> Request {
    Request {
        transcript: transcript.into(),
        focus,
        session_id: SESSION.into(),
        at_ms,
    }
}

async fn asked(
    coordinator: &mut Coordinator,
    office: &mut Shared,
    request: Request,
    model: Option<Matcher<'_>>,
) -> Option<Offered> {
    assert!(coordinator.request(request.clone()));
    let at = request.at_ms;
    let ready = coordinator.due(office, at)?;
    let decided = Coordinator::decide(ready, model).await;
    let staged = coordinator.settle(decided, office, |_| at)?;
    coordinator.present(staged, office, |_| at)
}

async fn said(
    coordinator: &mut Coordinator,
    office: &mut Shared,
    words: &str,
    focus: Focus,
    at_ms: u64,
) -> Option<Offered> {
    asked(coordinator, office, request(words, focus, at_ms), None).await
}

fn presence(at_ms: u64, at: Spot) -> Presence {
    let (app, window) = match &at {
        Spot::File { .. } => (FINDER, "Intake"),
        Spot::Field { .. } => (FORMS, "Request R-3"),
        Spot::Row { .. } => (NUMBERS, "Lanterns"),
    };
    Presence {
        session_id: SESSION.into(),
        at_ms,
        app: ChangeApp {
            bundle_id: None,
            name: app.into(),
        },
        window: Some(window.into()),
        at,
    }
}

async fn landed(
    coordinator: &mut Coordinator,
    office: &mut Shared,
    presence: Presence,
) -> Option<Offered> {
    let at_ms = presence.at_ms;
    coordinator.arrive(&presence, office);
    let ready = coordinator.due(office, at_ms)?;
    let decided = Coordinator::decide(ready, None).await;
    let staged = coordinator.settle(decided, office, |_| at_ms)?;
    coordinator.present(staged, office, |_| at_ms)
}

fn row(key: &str) -> Spot {
    Spot::Row {
        document: "Lanterns".into(),
        table: TABLE.into(),
        row_key: key.into(),
    }
}

async fn arrive(
    coordinator: &mut Coordinator,
    office: &mut Shared,
    key: &str,
    at_ms: u64,
) -> Option<Offered> {
    coordinator.arrive(&presence(at_ms, row(key)), office);
    let ready = coordinator.due(office, at_ms)?;
    let decided = Coordinator::decide(ready, None).await;
    let staged = coordinator.settle(decided, office, |_| at_ms)?;
    coordinator.present(staged, office, |_| at_ms)
}

fn queue(offered: &Offered) -> Vec<(String, String)> {
    offered
        .changes()
        .iter()
        .map(|change| match &change.target {
            Target::Cells { row, values, .. } => (row.clone(), values[0].value.clone()),
            other => panic!("unexpected {other:?}"),
        })
        .collect()
}

fn suggestion(key: &str, value: &str) -> Focus {
    Focus::Suggestion {
        changes: vec![Change {
            app: NUMBERS.into(),
            summary: "Set Queue".into(),
            target: Target::Cells {
                table: TABLE.into(),
                row: key.into(),
                values: vec![Cell {
                    column: "Queue".into(),
                    value: value.into(),
                    before: Some(String::new()),
                    guessed: false,
                }],
            },
        }],
    }
}

fn cells(column: &str, when: &str, value: &str) -> Rule {
    Rule::Cells {
        app: NUMBERS.into(),
        table: TABLE.into(),
        when: When {
            column: column.into(),
            value: when.into(),
        },
        column: "Queue".into(),
        value: value.into(),
    }
}

async fn corrected(coordinator: &mut Coordinator, office: &mut Shared, key: &str, at_ms: u64) {
    let offered = said(
        coordinator,
        office,
        "no, Purchasing",
        suggestion(key, "Vendor review"),
        at_ms,
    )
    .await
    .unwrap();
    assert_eq!(queue(&offered), [(key.to_owned(), "Purchasing".to_owned())]);
    let (done, _) = tab(coordinator, offered, office, at_ms + 100);
    assert!(verified(&done));
}

#[tokio::test]
async fn a_correction_becomes_a_rule_that_offers_the_next_renewal_after_a_restart() {
    let (_dir, path) = path();
    let mut office = office();
    let mut coordinator = carry(&path);
    corrected(&mut coordinator, &mut office, "L-502", 1_000).await;
    let rule = cells("Category", "Renewal", "Purchasing");
    let remembered = coordinator.memory().rules();
    assert_eq!(remembered.len(), 1);
    assert_eq!(remembered[0].rule, rule);
    assert_eq!(remembered[0].source, Origin::Correct);
    assert_eq!(remembered[0].uses, 0);
    drop(coordinator);

    let mut coordinator = carry(&path);
    assert_eq!(coordinator.memory().rules()[0].rule, rule);
    let offered = arrive(&mut coordinator, &mut office, "L-504", 3_000)
        .await
        .unwrap();
    assert!(!offered.explicit());
    assert_eq!(queue(&offered), [("L-504".into(), "Purchasing".into())]);
    assert_eq!(office.cell("L-504", "Queue"), "");
    let (done, _) = tab(&mut coordinator, offered, &mut office, 3_200);
    assert!(verified(&done));
    assert_eq!(office.cell("L-504", "Queue"), "Purchasing");
    assert_eq!(coordinator.memory().rules()[0].uses, 1);
    assert_eq!(Memory::open(&path).unwrap().rules()[0].uses, 1);
}

#[tokio::test]
async fn a_correction_that_does_not_generalise_stores_nothing() {
    let (_dir, path) = path();
    let mut office = office();
    let mut coordinator = carry(&path);
    corrected(&mut coordinator, &mut office, "L-505", 1_000).await;
    corrected(&mut coordinator, &mut office, "L-501", 2_000).await;
    assert!(coordinator.memory().rules().is_empty());
    assert!(Memory::open(&path).unwrap().rules().is_empty());
}

#[test]
fn the_grammar_reads_remember_and_never() {
    assert_eq!(
        parse("Remember: new vendors go to Vendor review."),
        Said::Remember {
            when: "new vendors".into(),
            then: "Vendor review".into(),
        }
    );
    assert_eq!(
        parse("remember that renewals should go to purchasing"),
        Said::Remember {
            when: "renewals".into(),
            then: "purchasing".into(),
        }
    );
    assert_eq!(
        parse("Never suggest Vendor review here"),
        Said::Never {
            value: "Vendor review".into(),
        }
    );
    assert_eq!(
        parse("move these to Vendor review"),
        Said::Set {
            target: Some("these".into()),
            value: "Vendor review".into(),
        }
    );
    for unclear in ["remember", "remember: new vendors", "never suggest"] {
        assert_eq!(parse(unclear), Said::Unclear, "{unclear:?}");
    }
}

#[tokio::test]
async fn remember_shows_the_rule_and_only_tab_stores_it() {
    let (_dir, path) = path();
    let mut office = office();
    let mut coordinator = carry(&path);
    let words = "remember: new vendors go to Vendor review";
    let offered = said(
        &mut coordinator,
        &mut office,
        words,
        rows(&["L-501"], None),
        1_000,
    )
    .await
    .unwrap();
    let rule = cells("Category", "New vendor", "Vendor review");
    assert!(offered.explicit());
    assert!(offered.changes().is_empty());
    assert_eq!(offered.rule(), Some(&rule));
    coordinator.end(offered, OfferExit::Dismissed);
    assert!(coordinator.memory().rules().is_empty());

    let offered = said(
        &mut coordinator,
        &mut office,
        words,
        rows(&["L-501"], None),
        2_000,
    )
    .await
    .unwrap();
    let (kept, _) = coordinator.confirm(offered, 2_100);
    assert_eq!(kept.unwrap(), Some(rule.clone()));
    assert!(office.log().is_empty());
    let reopened = Memory::open(&path).unwrap();
    assert_eq!(reopened.rules()[0].rule, rule);
    assert_eq!(reopened.rules()[0].source, Origin::Explicit);

    let offered = arrive(&mut coordinator, &mut office, "L-503", 3_000)
        .await
        .unwrap();
    assert_eq!(queue(&offered), [("L-503".into(), "Vendor review".into())]);
}

fn edit(key: &str, at_ms: u64) -> ObservedEdit {
    ObservedEdit {
        at_ms,
        app: NUMBERS.into(),
        item: ItemKey::new(key),
        target: Target::Cells {
            table: TABLE.into(),
            row: key.into(),
            values: vec![Cell {
                column: "Queue".into(),
                value: "Vendor review".into(),
                before: Some(String::new()),
                guessed: false,
            }],
        },
    }
}

fn two_by_hand(coordinator: &mut Coordinator, office: &Shared) {
    for (key, at) in [("L-501", 1_000), ("L-503", 1_500)] {
        office.set(key, "Queue", "Vendor review");
        assert!(coordinator.record(edit(key, at)));
    }
}

#[tokio::test]
async fn an_accepted_learned_routine_survives_a_restart() {
    let (_dir, path) = path();
    let mut office = office();
    let mut coordinator = carry(&path);
    two_by_hand(&mut coordinator, &office);
    let offered = arrive(&mut coordinator, &mut office, "L-506", 2_000)
        .await
        .unwrap();
    assert_eq!(queue(&offered), [("L-506".into(), "Vendor review".into())]);
    assert!(coordinator.memory().rules().is_empty());
    let (done, _) = tab(&mut coordinator, offered, &mut office, 2_100);
    assert!(verified(&done));
    let rule = cells("Category", "New vendor", "Vendor review");
    assert_eq!(coordinator.memory().rules()[0].rule, rule);
    assert_eq!(coordinator.memory().rules()[0].source, Origin::Learned);
    drop(coordinator);

    let mut coordinator = carry(&path);
    assert!(coordinator.history().is_empty());
    let offered = arrive(&mut coordinator, &mut office, "L-507", 4_000)
        .await
        .unwrap();
    assert_eq!(queue(&offered), [("L-507".into(), "Vendor review".into())]);
    assert!(
        arrive(&mut coordinator, &mut office, "L-504", 5_000)
            .await
            .is_none(),
        "a renewal matches no rule and no learned routine"
    );
}

#[tokio::test]
async fn never_keeps_a_learned_offer_quiet() {
    let (_dir, path) = path();
    let mut office = office();
    let mut coordinator = carry(&path);
    let offered = said(
        &mut coordinator,
        &mut office,
        "never suggest Vendor review here",
        rows(&["L-501"], None),
        500,
    )
    .await
    .unwrap();
    let (kept, _) = coordinator.confirm(offered, 600);
    assert_eq!(
        kept.unwrap(),
        Some(Rule::Never {
            app: NUMBERS.into(),
            table: TABLE.into(),
            when: None,
            column: "Queue".into(),
            value: "Vendor review".into(),
        })
    );
    two_by_hand(&mut coordinator, &office);
    assert!(
        arrive(&mut coordinator, &mut office, "L-506", 2_000)
            .await
            .is_none()
    );
    assert_eq!(office.cell("L-506", "Queue"), "");
}

#[tokio::test]
async fn disagreeing_rules_or_fresh_evidence_stay_quiet() {
    let (_dir, path) = path();
    let mut memory = Memory::open(&path).unwrap();
    memory
        .remember(
            cells("Category", "Renewal", "Purchasing"),
            Origin::Explicit,
            1,
        )
        .unwrap();
    memory
        .remember(
            cells("Maker", "Ember Row", "Vendor review"),
            Origin::Explicit,
            2,
        )
        .unwrap();
    drop(memory);
    let mut office = office();
    let mut coordinator = carry(&path);
    assert!(
        arrive(&mut coordinator, &mut office, "L-504", 1_000)
            .await
            .is_none(),
        "two rules disagree on L-504"
    );

    coordinator.memory_mut().forget(1).unwrap();
    office.set("L-502", "Queue", "Vendor review");
    assert!(
        arrive(&mut coordinator, &mut office, "L-504", 2_000)
            .await
            .is_none(),
        "another renewal already went elsewhere"
    );

    office.set("L-502", "Queue", "");
    office.set("L-504", "Queue", "On hold");
    assert!(
        arrive(&mut coordinator, &mut office, "L-504", 3_000)
            .await
            .is_none(),
        "the row already holds another value"
    );
    office.set("L-504", "Queue", "");
    assert!(
        arrive(&mut coordinator, &mut office, "L-504", 4_000)
            .await
            .is_some()
    );
    assert!(office.log().is_empty());
}

#[tokio::test]
async fn forgetting_removes_the_rule() {
    let (_dir, path) = path();
    let mut memory = Memory::open(&path).unwrap();
    memory
        .remember(
            cells("Category", "Renewal", "Purchasing"),
            Origin::Correct,
            1,
        )
        .unwrap();
    memory
        .remember(
            cells("Category", "New vendor", "Vendor review"),
            Origin::Explicit,
            2,
        )
        .unwrap();
    assert_eq!(
        memory.rules()[0].rule.describe(),
        "Category Renewal → Queue Purchasing"
    );
    assert!(memory.forget(0).unwrap());
    assert!(!memory.forget(5).unwrap());
    assert_eq!(Memory::open(&path).unwrap().rules().len(), 1);
    drop(memory);

    let mut office = office();
    let mut coordinator = carry(&path);
    assert!(
        arrive(&mut coordinator, &mut office, "L-504", 1_000)
            .await
            .is_none()
    );
    coordinator.memory_mut().forget_all().unwrap();
    assert!(
        arrive(&mut coordinator, &mut office, "L-503", 2_000)
            .await
            .is_none()
    );
    assert!(Memory::open(&path).unwrap().rules().is_empty());
}

#[tokio::test]
async fn a_stale_read_at_tab_writes_nothing_and_counts_no_use() {
    let (_dir, path) = path();
    let mut memory = Memory::open(&path).unwrap();
    memory
        .remember(
            cells("Category", "Renewal", "Purchasing"),
            Origin::Correct,
            1,
        )
        .unwrap();
    drop(memory);
    let mut office = office();
    let mut coordinator = carry(&path);
    let offered = arrive(&mut coordinator, &mut office, "L-504", 1_000)
        .await
        .unwrap();
    office.set("L-504", "Queue", "On hold");
    let (done, _) = tab(&mut coordinator, offered, &mut office, 1_200);
    assert!(matches!(done, Err(Declined::Changed)));
    assert_eq!(office.cell("L-504", "Queue"), "On hold");
    assert!(office.log().is_empty());
    assert_eq!(Memory::open(&path).unwrap().rules()[0].uses, 0);
}

fn completion(answer: Value) -> Value {
    json!({
        "id": "resp_memory", "model": "test-model", "status": "completed",
        "output": [{"type":"message", "id":"msg_memory", "role":"assistant", "status":"completed",
            "content":[{"type":"output_text","text":answer.to_string(),"annotations":[]}]}],
        "usage": {"input_tokens": 50, "output_tokens": 9, "total_tokens": 59}
    })
}

#[tokio::test]
async fn memory_values_never_reach_langfuse_and_reach_the_opt_in_model_only_as_context() {
    let (dir, path) = path();
    let mut memory = Memory::open(&path).unwrap();
    memory
        .remember(
            cells("Category", "Renewal", "Purchasing"),
            Origin::Correct,
            1,
        )
        .unwrap();
    drop(memory);
    let mut office = office();
    let mut coordinator = carry(&path);
    let offered = arrive(&mut coordinator, &mut office, "L-504", 1_000)
        .await
        .unwrap();
    let (done, trace) = tab(&mut coordinator, offered, &mut office, 1_200);
    assert!(verified(&done));
    let exported = shared::langfuse_body(&trace).await;
    assert!(exported.contains("carry-memory"));
    let root = dir.path().to_string_lossy().into_owned();
    for secret in [
        "Renewal",
        "Purchasing",
        "Category",
        "Queue",
        TABLE,
        "L-504",
        SESSION,
        root.as_str(),
    ] {
        assert!(!exported.contains(secret), "{secret} reached Langfuse");
    }

    let answer =
        json!({"steps": [{"tool":"remember","when":"new vendors","then":"Vendor review"}]});
    let http = RecordingHttpClient::new(completion(answer).to_string());
    let client = OpenAIConfig::new("test").connect(http.clone());
    let model = Matcher::Description {
        client: &client,
        model: "test-model",
        identity: &[],
    };
    let offered = asked(
        &mut coordinator,
        &mut office,
        request(
            "from now on new vendors go to vendor review",
            rows(&["L-501"], None),
            2_000,
        ),
        Some(model),
    )
    .await
    .unwrap();
    assert_eq!(
        offered.rule(),
        Some(&cells("Category", "New vendor", "Vendor review"))
    );
    let prompt = String::from_utf8(http.requests()[0].body.to_vec()).unwrap();
    for value in ["Moth & Wick", "L-500", "New vendor\""] {
        assert!(!prompt.contains(value), "{value} reached the model");
    }
    assert!(
        prompt.contains("Category Renewal → Queue Purchasing"),
        "the opt-in model sees remembered rules as context"
    );
    let (_, trace) = coordinator.confirm(offered, 2_100);
    let exported = shared::langfuse_body(&trace).await;
    for secret in ["new vendors", "New vendor", "Vendor review", "Category"] {
        assert!(!exported.contains(secret), "{secret} reached Langfuse");
    }
}

fn files(names: &[&str]) -> Focus {
    Focus::Files {
        app: FINDER.into(),
        folder: "Intake".into(),
        names: names.iter().map(|name| (*name).to_owned()).collect(),
    }
}

#[tokio::test]
async fn selected_files_move_and_an_unselected_file_stays() {
    let mut office = office();
    office.front(FINDER);
    let mut coordinator = Coordinator::default();
    let offered = said(
        &mut coordinator,
        &mut office,
        "move these to vendor review",
        files(&["L-501.txt", "L-503.txt"]),
        1_000,
    )
    .await
    .unwrap();
    let moves = offered
        .changes()
        .iter()
        .map(|change| match &change.target {
            Target::File { name, from, to } => (name.clone(), from.clone(), to.clone()),
            other => panic!("unexpected {other:?}"),
        })
        .collect::<Vec<_>>();
    assert_eq!(
        moves,
        [
            ("L-501.txt".into(), "Intake".into(), "Vendor review".into()),
            ("L-503.txt".into(), "Intake".into(), "Vendor review".into()),
        ]
    );
    assert_eq!(office.files("Intake").len(), 3);
    let (done, _) = tab(&mut coordinator, offered, &mut office, 1_200);
    assert!(verified(&done));
    assert_eq!(office.files("Intake"), ["L-505.txt"]);
    assert_eq!(office.files("Vendor review"), ["L-501.txt", "L-503.txt"]);

    for (words, names) in [
        ("move these to Archive", &["L-505.txt"][..]),
        ("move these to Purchasing", &["L-509.txt"][..]),
        ("move these to Intake", &["L-505.txt"][..]),
    ] {
        assert!(
            said(&mut coordinator, &mut office, words, files(names), 2_000)
                .await
                .is_none(),
            "{words}"
        );
    }
    assert_eq!(office.files("Intake"), ["L-505.txt"]);
}

fn moved(name: &str, at_ms: u64) -> ObservedEdit {
    ObservedEdit {
        at_ms,
        app: FINDER.into(),
        item: ItemKey::new(name.trim_end_matches(".txt")),
        target: Target::File {
            name: name.into(),
            from: "Intake".into(),
            to: "Purchasing".into(),
        },
    }
}

fn file(name: &str, at_ms: u64) -> Presence {
    presence(
        at_ms,
        Spot::File {
            folder: "Intake".into(),
            name: name.into(),
        },
    )
}

#[tokio::test]
async fn an_accepted_file_routine_becomes_a_folder_rule_that_survives_a_restart() {
    let (_dir, path) = path();
    let mut office = office();
    office.front(FINDER);
    office.0.borrow_mut().folders.insert(
        "Intake".into(),
        ["L-505.txt", "L-506.txt", "L-507.txt"]
            .map(String::from)
            .to_vec(),
    );
    office.0.borrow_mut().folders.insert(
        "Purchasing".into(),
        ["L-501.txt", "L-503.txt"].map(String::from).to_vec(),
    );
    let mut coordinator = carry(&path);
    assert!(coordinator.record(moved("L-501.txt", 1_000)));
    assert!(coordinator.record(moved("L-503.txt", 1_500)));
    let offered = landed(&mut coordinator, &mut office, file("L-505.txt", 2_000))
        .await
        .unwrap();
    let (done, _) = tab(&mut coordinator, offered, &mut office, 2_100);
    assert!(verified(&done));
    let rule = Rule::File {
        app: FINDER.into(),
        from: "Intake".into(),
        to: "Purchasing".into(),
    };
    assert_eq!(coordinator.memory().rules()[0].rule, rule);
    assert_eq!(rule.describe(), "Files in Intake → Purchasing");
    drop(coordinator);

    let mut coordinator = carry(&path);
    let offered = landed(&mut coordinator, &mut office, file("L-506.txt", 4_000))
        .await
        .unwrap();
    assert!(matches!(
        &offered.changes()[0].target,
        Target::File { name, to, .. } if name == "L-506.txt" && to == "Purchasing"
    ));
    let (done, _) = tab(&mut coordinator, offered, &mut office, 4_100);
    assert!(verified(&done));
    assert_eq!(office.files("Intake"), ["L-507.txt"]);
    assert!(
        landed(&mut coordinator, &mut office, file("L-509.txt", 5_000))
            .await
            .is_none(),
        "a file that is not in the folder is never moved"
    );
}

fn filled(window: &str, at_ms: u64) -> ObservedEdit {
    ObservedEdit {
        at_ms,
        app: FORMS.into(),
        item: ItemKey::new(window),
        target: Target::Text {
            fields: vec![carry_agent::Field {
                label: "Owner".into(),
                value: "Wren".into(),
                before: Some(String::new()),
                guessed: false,
            }],
        },
    }
}

fn blank_form(office: &Shared, owner: &str) {
    office.0.borrow_mut().slots = [("Owner", owner), ("Note", "")]
        .map(|(label, value)| Slot {
            label: label.into(),
            value: value.into(),
            secure: false,
        })
        .to_vec();
}

fn field(at_ms: u64) -> Presence {
    presence(
        at_ms,
        Spot::Field {
            label: "Owner".into(),
        },
    )
}

#[tokio::test]
async fn an_accepted_form_routine_becomes_a_label_rule_that_fills_the_next_form() {
    let (_dir, path) = path();
    let mut office = office();
    office.front(FORMS);
    blank_form(&office, "");
    let mut coordinator = carry(&path);
    assert!(coordinator.record(filled("Request R-1", 1_000)));
    assert!(coordinator.record(filled("Request R-2", 1_500)));
    let offered = landed(&mut coordinator, &mut office, field(2_000))
        .await
        .unwrap();
    let (done, _) = tab(&mut coordinator, offered, &mut office, 2_100);
    assert!(verified(&done));
    let rule = Rule::Form {
        app: FORMS.into(),
        label: "Owner".into(),
        value: "Wren".into(),
    };
    assert_eq!(coordinator.memory().rules()[0].rule, rule);
    assert_eq!(rule.describe(), "Owner → Wren in Lantern forms");
    drop(coordinator);

    blank_form(&office, "");
    let mut coordinator = carry(&path);
    let offered = landed(&mut coordinator, &mut office, field(4_000))
        .await
        .unwrap();
    assert!(matches!(
        &offered.changes()[0].target,
        Target::Text { fields } if fields[0].value == "Wren"
    ));
    coordinator.end(offered, OfferExit::Dismissed);

    blank_form(&office, "Ash");
    assert!(
        landed(&mut coordinator, &mut office, field(5_000))
            .await
            .is_none(),
        "a field that already holds another value stays quiet"
    );
    blank_form(&office, "Wren");
    assert!(
        landed(&mut coordinator, &mut office, field(6_000))
            .await
            .is_none(),
        "a field that already holds the value needs nothing"
    );
}

#[test]
fn the_memory_file_is_strict_and_newer_rules_replace_older_ones() {
    let (dir, path) = path();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, r#"{"version":2,"rules":[]}"#).unwrap();
    assert!(Memory::open(&path).is_err());
    std::fs::write(&path, r#"{"version":1,"rules":[],"extra":true}"#).unwrap();
    assert!(Memory::open(&path).is_err());
    std::fs::remove_file(&path).unwrap();

    let mut memory = Memory::open(&path).unwrap();
    assert!(memory.is_empty());
    let vendor = cells("Category", "New vendor", "Vendor review");
    assert!(
        memory
            .remember(vendor.clone(), Origin::Explicit, 1)
            .unwrap()
    );
    assert!(
        !memory
            .remember(vendor.clone(), Origin::Explicit, 2)
            .unwrap()
    );
    assert!(
        !memory
            .remember(
                cells("Queue", "New vendor", "Vendor review"),
                Origin::Explicit,
                3
            )
            .unwrap(),
        "a rule whose condition is its own target is invalid"
    );
    let never = Rule::Never {
        app: NUMBERS.into(),
        table: TABLE.into(),
        when: Some(When {
            column: "Category".into(),
            value: "New vendor".into(),
        }),
        column: "Queue".into(),
        value: "Vendor review".into(),
    };
    assert_eq!(
        never.describe(),
        "Never Queue Vendor review for Category New vendor"
    );
    assert!(memory.remember(never.clone(), Origin::Explicit, 4).unwrap());
    assert_eq!(memory.rules().len(), 1, "never replaces the opposite rule");
    assert_eq!(memory.rules()[0].rule, never);
    let purchasing = cells("Category", "New vendor", "Purchasing");
    assert!(
        memory
            .remember(purchasing.clone(), Origin::Correct, 5)
            .unwrap()
    );
    assert!(memory.remember(vendor.clone(), Origin::Correct, 6).unwrap());
    let kept: Vec<&Rule> = memory.rules().iter().map(|kept| &kept.rule).collect();
    assert_eq!(kept, [&vendor], "a newer rule for the same condition wins");
    assert_eq!(vendor.kind(), "cells");
    assert_eq!(vendor.app(), NUMBERS);
    assert!(memory.take_error().is_none());
    drop(dir);
}

#[tokio::test]
async fn remember_binds_only_clear_names_and_tab_is_the_only_way_to_store() {
    let (_dir, path) = path();
    let mut office = office();
    let mut coordinator = carry(&path);
    for (at, words, column) in [
        (1_000, "remember: unknown makers go to Vendor review", None),
        (2_000, "remember: new vendors go to Holding", None),
        (3_000, "never suggest Holding", None),
    ] {
        assert!(
            said(
                &mut coordinator,
                &mut office,
                words,
                rows(&["L-501"], column),
                at
            )
            .await
            .is_none(),
            "{words}"
        );
    }
    let offered = said(
        &mut coordinator,
        &mut office,
        "remember: renewals go to Holding",
        rows(&["L-502"], Some("Queue")),
        4_000,
    )
    .await
    .unwrap();
    assert_eq!(
        offered.rule(),
        Some(&cells("Category", "Renewal", "Holding"))
    );
    let (done, _) = tab(&mut coordinator, offered, &mut office, 4_100);
    assert!(matches!(done, Err(Declined::Changed)));
    assert!(
        coordinator.memory().rules().is_empty(),
        "Tab on the marker alone stores nothing"
    );

    let offered = said(
        &mut coordinator,
        &mut office,
        "never suggest Holding here",
        rows(&["L-502"], Some("Queue")),
        5_000,
    )
    .await
    .unwrap();
    let (kept, _) = coordinator.confirm(offered, 5_100);
    assert!(matches!(kept.unwrap(), Some(Rule::Never { value, .. }) if value == "Holding"));

    let offered = said(
        &mut coordinator,
        &mut office,
        "set these to Purchasing",
        rows(&["L-502"], Some("Queue")),
        6_000,
    )
    .await
    .unwrap();
    let (kept, _) = coordinator.confirm(offered, 6_100);
    assert_eq!(kept.unwrap(), None, "only a rule can be confirmed");
    assert_eq!(office.cell("L-502", "Queue"), "");
    assert_eq!(coordinator.memory().rules().len(), 1);
}
