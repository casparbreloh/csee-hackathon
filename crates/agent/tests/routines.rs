#[path = "support/adapter.rs"]
mod adapter;

use adapter::Spoken;
use carry_agent::{
    Adapter, Applied, Change, Executed, OfferExit, Outcome, Target, Trace,
    live::{Coordinator, Declined, Desk, Noticed, Offered},
    request::{Focus, Request},
    table::{Edit as Write, Sheet, Table},
    text::{Form, Slot, Text},
};
use carry_observation::{
    changes::{ChangeApp, ChangeConfig, ChangeEvent, Edit, Presence, Spot},
    live_source::{LiveSource, SourceStatus, WatchConfig},
    request_profiles::RequestProfiles,
};
use std::{cell::RefCell, collections::BTreeMap, io::Cursor, rc::Rc, time::Duration};

const NUMBERS: &str = "Numbers";
const FINDER: &str = "Finder";
const INTAKE: &str = "Intake";
const TEXTEDIT: &str = "TextEdit";
const DOCUMENT: &str = "Office";
const REQUESTS: &str = "Requests";
const INVOICES: &str = "Invoices";
const CONTRACTS: &str = "Contracts";
const INBOX: &str = "Invoices/Inbox";
const PAID: &str = "Invoices/Paid";
const REVIEW: &str = "Contracts/Review";
const APPROVED: &str = "Contracts/Approved";
const SESSION: &str = "routine-session-1";
const DEADLINE: Duration = Duration::from_secs(5);

#[derive(Default)]
struct Office {
    front: String,
    window: String,
    tables: BTreeMap<String, Vec<Vec<String>>>,
    forms: BTreeMap<String, Vec<(String, String)>>,
    folders: BTreeMap<String, Vec<String>>,
    log: Vec<String>,
}

#[derive(Clone)]
struct Shared(Rc<RefCell<Office>>);

fn grid(rows: &[&[&str]]) -> Vec<Vec<String>> {
    rows.iter()
        .map(|row| row.iter().map(|cell| (*cell).to_owned()).collect())
        .collect()
}

fn names(files: &[&str]) -> Vec<String> {
    files.iter().map(|name| (*name).to_owned()).collect()
}

fn desk() -> Shared {
    let mut office = Office::default();
    office.tables.insert(
        REQUESTS.into(),
        grid(&[
            &["Request", "Supplier", "Category", "Queue"],
            &["P-201", "Atlas Paper", "New vendor", ""],
            &["P-202", "Harbor Ink", "New vendor", ""],
            &["P-203", "Quill Lane", "Renewal", ""],
            &["P-204", "Moth & Wick", "New vendor", ""],
            &["P-205", "Ember Row", "Renewal", ""],
            &["P-206", "Lumen Dock", "Renewal", ""],
        ]),
    );
    office.tables.insert(
        INVOICES.into(),
        grid(&[
            &["Invoice", "Vendor", "Amount", "Status"],
            &["INV-301", "Atlas Paper", "120.00", "Open"],
            &["INV-302", "Harbor Ink", "75.50", "Open"],
            &["INV-303", "Quill Lane", "42.00", "Open"],
            &["INV-304", "Ember Row", "310.00", "Paid"],
        ]),
    );
    office.tables.insert(
        CONTRACTS.into(),
        grid(&[
            &["Contract", "Client", "Manager", "Approver", "Status"],
            &["C-401", "Northwind", "Lea Park", "", "Draft"],
            &["C-402", "Bluebird", "Sam Ortiz", "", "Draft"],
            &["C-403", "Fernhill", "Lea Park", "", "Draft"],
            &["C-404", "Juniper", "Ida Moss", "", "Draft"],
        ]),
    );
    for (window, department) in [
        ("Intake R-501", "Facilities"),
        ("Intake R-502", "Facilities"),
        ("Intake R-503", "Finance"),
        ("Intake R-504", "Facilities"),
    ] {
        office.forms.insert(
            window.into(),
            vec![
                ("Department".into(), department.into()),
                ("Owner".into(), String::new()),
                ("Queue".into(), String::new()),
            ],
        );
    }
    office.folders.insert(
        INBOX.into(),
        names(&["INV-301.pdf", "INV-302.pdf", "INV-303.pdf"]),
    );
    office.folders.insert(PAID.into(), Vec::new());
    office.folders.insert(
        REVIEW.into(),
        names(&["C-401.pdf", "C-402.pdf", "C-403.pdf", "C-404.pdf"]),
    );
    office.folders.insert(APPROVED.into(), Vec::new());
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

    fn set(&self, table: &str, row: &str, column: &str, value: &str) {
        let mut office = self.0.borrow_mut();
        let grid = office.tables.get_mut(table).unwrap();
        let at = grid[0].iter().position(|name| name == column).unwrap();
        grid.iter_mut().find(|cells| cells[0] == row).unwrap()[at] = value.into();
    }

    fn field(&self, window: &str, label: &str) -> String {
        self.0.borrow().forms[window]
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
}

impl Desk for Shared {
    type Error = String;

    fn frontmost(&mut self, app: &str) -> bool {
        self.0.borrow().front == app
    }

    fn table(&mut self, _app: &str, table: &str) -> Result<Vec<Vec<String>>, String> {
        self.0
            .borrow()
            .tables
            .get(table)
            .cloned()
            .ok_or_else(|| format!("no table {table}"))
    }

    fn fields(&mut self, _app: &str) -> Result<Vec<Slot>, String> {
        let office = self.0.borrow();
        Ok(office.forms[&office.window]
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
            .ok_or("no folder")?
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

fn app(name: &str) -> ChangeApp {
    ChangeApp {
        bundle_id: Some(format!("com.example.{}", name.to_lowercase())),
        name: name.into(),
    }
}

#[derive(Default)]
struct Tape {
    sequence: u64,
    lines: Vec<String>,
}

impl Tape {
    fn change(mut self, at_ms: u64, app_name: &str, window: Option<&str>, change: Edit) -> Self {
        self.sequence += 1;
        let event = ChangeEvent {
            session_id: SESSION.into(),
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
            session_id: SESSION.into(),
            at_ms,
            app: app(app_name),
            window: window.map(str::to_owned),
            at,
        };
        self.lines.push(serde_json::to_string(&presence).unwrap());
        self
    }

    fn cell(self, at_ms: u64, table: &str, row: &str, column: &str, change: (&str, &str)) -> Self {
        let (before, after) = change;
        self.change(
            at_ms,
            NUMBERS,
            Some(DOCUMENT),
            Edit::Cell {
                document: DOCUMENT.into(),
                table: table.into(),
                row_key: row.into(),
                column: column.into(),
                before: before.into(),
                after: after.into(),
            },
        )
    }

    fn row(self, at_ms: u64, table: &str, row: &str) -> Self {
        self.presence(
            at_ms,
            NUMBERS,
            Some(DOCUMENT),
            Spot::Row {
                document: DOCUMENT.into(),
                table: table.into(),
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

    fn moved(self, at_ms: u64, name: &str, from: &str, to: &str) -> Self {
        self.change(
            at_ms,
            FINDER,
            None,
            Edit::FileMove {
                name: name.into(),
                from_folder: from.into(),
                to_folder: to.into(),
            },
        )
    }

    fn picked(self, at_ms: u64, folder: &str, name: &str) -> Self {
        self.presence(
            at_ms,
            FINDER,
            None,
            Spot::File {
                folder: folder.into(),
                name: name.into(),
            },
        )
    }

    fn play(&self, coordinator: &mut Coordinator, office: &mut Shared) -> Vec<Noticed> {
        let config = WatchConfig::new(RequestProfiles::default())
            .with_changes(ChangeConfig::new().with_file_root("/Users/fictional"));
        let source = LiveSource::replay_changes(
            config,
            Cursor::new(self.lines.join("\n").into_bytes()),
            Duration::ZERO,
        );
        assert_eq!(source.wait(DEADLINE), SourceStatus::Finished);
        let noticed = std::iter::from_fn(|| source.try_recv_change())
            .map(|change| coordinator.notice(&change))
            .collect();
        for presence in std::iter::from_fn(|| source.try_recv_presence()) {
            coordinator.arrive(&presence, office);
        }
        noticed
    }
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

async fn landed(
    coordinator: &mut Coordinator,
    office: &mut Shared,
    tape: Tape,
    now_ms: u64,
) -> Option<Offered> {
    tape.play(coordinator, office);
    offered(coordinator, office, now_ms).await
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

fn verified(done: &Result<Executed<String>, Declined>) -> bool {
    done.as_ref().is_ok_and(|done| {
        !done.applied.is_empty()
            && done
                .applied
                .iter()
                .all(|step| matches!(step, Applied::Outcome(Outcome::Verified)))
    })
}

async fn corrected(
    coordinator: &mut Coordinator,
    office: &mut Shared,
    offer: Offered,
    words: &str,
    now_ms: u64,
) -> Option<Offered> {
    let changes = offer.changes().to_vec();
    coordinator.end(offer, OfferExit::Dismissed);
    assert!(coordinator.request(Request {
        transcript: words.into(),
        focus: Focus::Suggestion { changes },
        session_id: SESSION.into(),
        at_ms: now_ms,
    }));
    offered(coordinator, office, now_ms).await
}

fn cells(offer: &Offered) -> Vec<(String, String, String)> {
    offer
        .changes()
        .iter()
        .flat_map(|change| match &change.target {
            Target::Cells { row, values, .. } => values
                .iter()
                .map(|cell| (row.clone(), cell.column.clone(), cell.value.clone()))
                .collect::<Vec<_>>(),
            other => panic!("expected cells, got {other:?}"),
        })
        .collect()
}

fn fills(offer: &Offered) -> Vec<(String, String)> {
    offer
        .changes()
        .iter()
        .flat_map(|change| match &change.target {
            Target::Text { fields } => fields
                .iter()
                .map(|field| (field.label.clone(), field.value.clone()))
                .collect::<Vec<_>>(),
            other => panic!("expected fields, got {other:?}"),
        })
        .collect()
}

fn set(row: &str, column: &str, value: &str) -> (String, String, String) {
    (row.into(), column.into(), value.into())
}

fn fill(label: &str, value: &str) -> (String, String) {
    (label.into(), value.into())
}

fn moves(offer: &Offered) -> Vec<Target> {
    offer
        .changes()
        .iter()
        .map(|change| change.target.clone())
        .collect()
}

fn move_to(name: &str, from: &str, to: &str) -> Target {
    Target::File {
        name: name.into(),
        from: from.into(),
        to: to.into(),
    }
}

fn routed(rows: &[(&str, &str)], start_ms: u64) -> Tape {
    rows.iter()
        .zip(0..)
        .fold(Tape::default(), |tape, ((row, queue), step)| {
            tape.cell(start_ms + step * 1_000, REQUESTS, row, "Queue", ("", queue))
        })
}

fn paid(rows: &[&str], start_ms: u64) -> Tape {
    rows.iter()
        .zip(0..)
        .fold(Tape::default(), |tape, (row, step)| {
            tape.cell(
                start_ms + step * 1_000,
                INVOICES,
                row,
                "Status",
                ("Open", "Paid"),
            )
        })
}

fn filed(rows: &[&str], start_ms: u64) -> Tape {
    rows.iter()
        .zip(0..)
        .fold(Tape::default(), |tape, (row, step)| {
            tape.moved(start_ms + step * 1_000, &format!("{row}.pdf"), INBOX, PAID)
        })
}

fn intake(owners: &[(&str, &str)], start_ms: u64) -> Tape {
    owners
        .iter()
        .zip(0..)
        .fold(Tape::default(), |tape, ((window, owner), step)| {
            let at_ms = start_ms + step * 1_000;
            tape.field(at_ms, window, "Owner", owner).field(
                at_ms + 300,
                window,
                "Queue",
                "Facilities desk",
            )
        })
}

async fn at_row(
    carry: &mut Coordinator,
    office: &mut Shared,
    table: &str,
    row: &str,
    at_ms: u64,
) -> Option<Offered> {
    office.front(NUMBERS);
    landed(carry, office, Tape::default().row(at_ms, table, row), at_ms).await
}

async fn at_file(
    carry: &mut Coordinator,
    office: &mut Shared,
    folder: &str,
    name: &str,
    at_ms: u64,
) -> Option<Offered> {
    office.front(FINDER);
    landed(
        carry,
        office,
        Tape::default().picked(at_ms, folder, name),
        at_ms,
    )
    .await
}

async fn at_form(
    carry: &mut Coordinator,
    office: &mut Shared,
    window: &str,
    at_ms: u64,
) -> Option<Offered> {
    office.focus(window);
    landed(
        carry,
        office,
        Tape::default().focus(at_ms, window, "Owner"),
        at_ms,
    )
    .await
}

#[tokio::test]
async fn routing_one_category_by_hand_offers_its_queue_from_the_second_example() {
    let mut office = desk();
    let mut carry = Coordinator::new(Vec::new());
    routed(&[("P-201", "Vendor review")], 1_000).play(&mut carry, &mut office);
    assert!(
        at_row(&mut carry, &mut office, REQUESTS, "P-204", 1_500)
            .await
            .is_none()
    );

    routed(&[("P-202", "Vendor review")], 2_000).play(&mut carry, &mut office);
    let offer = at_row(&mut carry, &mut office, REQUESTS, "P-204", 3_000)
        .await
        .unwrap();
    assert_eq!(cells(&offer), [set("P-204", "Queue", "Vendor review")]);
    assert_eq!(office.cell(REQUESTS, "P-204", "Queue"), "");
    let (done, _) = tab(&mut carry, offer, &mut office, 3_100);
    assert!(verified(&done));
    assert_eq!(office.cell(REQUESTS, "P-204", "Queue"), "Vendor review");
    assert_eq!(office.log(), ["write Requests"]);
}

#[tokio::test]
async fn no_purchasing_on_a_renewal_is_remembered_for_the_next_renewal_only() {
    let mut office = desk();
    let mut carry = Coordinator::new(Vec::new());
    routed(
        &[("P-201", "Vendor review"), ("P-202", "Vendor review")],
        1_000,
    )
    .play(&mut carry, &mut office);
    let offer = at_row(&mut carry, &mut office, REQUESTS, "P-203", 3_000)
        .await
        .unwrap();
    let fixed = corrected(&mut carry, &mut office, offer, "no, Purchasing", 3_100)
        .await
        .unwrap();
    assert_eq!(cells(&fixed), [set("P-203", "Queue", "Purchasing")]);
    let (done, _) = tab(&mut carry, fixed, &mut office, 3_200);
    assert!(verified(&done));

    let next = at_row(&mut carry, &mut office, REQUESTS, "P-205", 4_000)
        .await
        .unwrap();
    assert_eq!(cells(&next), [set("P-205", "Queue", "Purchasing")]);
    carry.end(next, OfferExit::Dismissed);
    let vendor = at_row(&mut carry, &mut office, REQUESTS, "P-204", 5_000)
        .await
        .unwrap();
    assert_eq!(cells(&vendor), [set("P-204", "Queue", "Vendor review")]);
    assert_eq!(office.cell(REQUESTS, "P-205", "Queue"), "");
}

#[tokio::test]
async fn routes_that_differ_by_category_stay_quiet_however_many_examples() {
    let mut office = desk();
    let mut carry = Coordinator::new(Vec::new());
    routed(
        &[
            ("P-201", "Vendor review"),
            ("P-203", "Purchasing"),
            ("P-202", "Vendor review"),
            ("P-205", "Purchasing"),
        ],
        1_000,
    )
    .play(&mut carry, &mut office);
    assert!(
        at_row(&mut carry, &mut office, REQUESTS, "P-204", 9_000)
            .await
            .is_none()
    );
    assert!(
        at_row(&mut carry, &mut office, REQUESTS, "P-206", 9_500)
            .await
            .is_none()
    );
    assert!(office.log().is_empty());
}

#[tokio::test]
async fn two_paid_invoices_offer_paid_on_the_next_and_skip_one_already_paid() {
    let mut office = desk();
    let mut carry = Coordinator::new(Vec::new());
    paid(&["INV-301", "INV-302"], 1_000).play(&mut carry, &mut office);
    assert!(
        at_row(&mut carry, &mut office, INVOICES, "INV-304", 3_000)
            .await
            .is_none()
    );

    let offer = at_row(&mut carry, &mut office, INVOICES, "INV-303", 4_000)
        .await
        .unwrap();
    assert_eq!(cells(&offer), [set("INV-303", "Status", "Paid")]);
    let (done, _) = tab(&mut carry, offer, &mut office, 4_100);
    assert!(verified(&done));
    assert_eq!(office.cell(INVOICES, "INV-303", "Status"), "Paid");
}

#[tokio::test]
async fn edits_elsewhere_and_a_reverted_typo_do_not_stop_the_paid_routine() {
    let mut office = desk();
    let mut carry = Coordinator::new(Vec::new());
    Tape::default()
        .cell(1_000, INVOICES, "INV-301", "Status", ("Open", "Paid"))
        .cell(
            1_500,
            INVOICES,
            "INV-304",
            "Vendor",
            ("Ember Row", "Ember Rows"),
        )
        .cell(
            1_600,
            INVOICES,
            "INV-304",
            "Vendor",
            ("Ember Rows", "Ember Row"),
        )
        .cell(1_700, CONTRACTS, "C-403", "Status", ("Draft", "Sent"))
        .cell(2_000, INVOICES, "INV-302", "Status", ("Open", "Paid"))
        .play(&mut carry, &mut office);
    let offer = at_row(&mut carry, &mut office, INVOICES, "INV-303", 3_000)
        .await
        .unwrap();
    assert_eq!(cells(&offer), [set("INV-303", "Status", "Paid")]);
}

#[tokio::test]
async fn a_later_example_that_disagrees_silences_the_paid_routine() {
    let mut office = desk();
    let mut carry = Coordinator::new(Vec::new());
    paid(&["INV-301", "INV-302"], 1_000)
        .cell(3_000, INVOICES, "INV-303", "Status", ("Open", "Disputed"))
        .play(&mut carry, &mut office);
    office.set(INVOICES, "INV-303", "Status", "Open");
    assert!(
        at_row(&mut carry, &mut office, INVOICES, "INV-303", 4_000)
            .await
            .is_none()
    );
    assert!(office.log().is_empty());
}

#[tokio::test]
async fn two_filed_invoices_offer_the_next_inbox_file_and_ignore_other_folders() {
    let mut office = desk();
    let mut carry = Coordinator::new(Vec::new());
    filed(&["INV-301"], 1_000).play(&mut carry, &mut office);
    assert!(
        at_file(&mut carry, &mut office, INBOX, "INV-303.pdf", 1_500)
            .await
            .is_none()
    );

    filed(&["INV-302"], 2_000).play(&mut carry, &mut office);
    assert!(
        at_file(&mut carry, &mut office, REVIEW, "C-401.pdf", 2_500)
            .await
            .is_none()
    );
    let offer = at_file(&mut carry, &mut office, INBOX, "INV-303.pdf", 3_000)
        .await
        .unwrap();
    assert_eq!(moves(&offer), [move_to("INV-303.pdf", INBOX, PAID)]);
    let (done, _) = tab(&mut carry, offer, &mut office, 3_100);
    assert!(verified(&done));
    assert_eq!(office.files(PAID), ["INV-303.pdf"]);
    assert_eq!(office.files(REVIEW).len(), 4);
}

#[tokio::test]
async fn paying_and_filing_by_hand_offers_each_half_where_it_happens() {
    let mut office = desk();
    let mut carry = Coordinator::new(Vec::new());
    let mut tape = Tape::default();
    for (at_ms, row) in [(1_000, "INV-301"), (2_000, "INV-302")] {
        tape = tape
            .cell(at_ms, INVOICES, row, "Status", ("Open", "Paid"))
            .moved(at_ms + 300, &format!("{row}.pdf"), INBOX, PAID);
    }
    assert_eq!(tape.play(&mut carry, &mut office), [Noticed::Recorded; 4]);

    let row = at_row(&mut carry, &mut office, INVOICES, "INV-303", 3_000)
        .await
        .unwrap();
    assert_eq!(cells(&row), [set("INV-303", "Status", "Paid")]);
    let (done, _) = tab(&mut carry, row, &mut office, 3_100);
    assert!(verified(&done));
    assert_eq!(office.files(INBOX).len(), 3);

    let file = at_file(&mut carry, &mut office, INBOX, "INV-303.pdf", 4_000)
        .await
        .unwrap();
    assert_eq!(moves(&file), [move_to("INV-303.pdf", INBOX, PAID)]);
    let (done, _) = tab(&mut carry, file, &mut office, 4_100);
    assert!(verified(&done));
    assert_eq!(office.files(PAID), ["INV-303.pdf"]);
}

#[tokio::test]
async fn an_approver_copied_from_the_manager_twice_is_copied_for_the_next_contract() {
    let mut office = desk();
    let mut carry = Coordinator::new(Vec::new());
    Tape::default()
        .cell(1_000, CONTRACTS, "C-401", "Approver", ("", "Lea Park"))
        .cell(2_000, CONTRACTS, "C-402", "Approver", ("", "Sam Ortiz"))
        .play(&mut carry, &mut office);
    let offer = at_row(&mut carry, &mut office, CONTRACTS, "C-404", 3_000)
        .await
        .unwrap();
    assert_eq!(cells(&offer), [set("C-404", "Approver", "Ida Moss")]);
    let (done, _) = tab(&mut carry, offer, &mut office, 3_100);
    assert!(verified(&done));
    assert_eq!(office.cell(CONTRACTS, "C-404", "Approver"), "Ida Moss");
    assert_eq!(office.cell(CONTRACTS, "C-403", "Approver"), "");
}

#[tokio::test]
async fn two_intake_forms_by_hand_fill_the_next_form() {
    let mut office = desk();
    let mut carry = Coordinator::new(Vec::new());
    intake(&[("Intake R-501", "Mira Okafor")], 1_000).play(&mut carry, &mut office);
    assert!(
        at_form(&mut carry, &mut office, "Intake R-504", 1_500)
            .await
            .is_none()
    );

    intake(&[("Intake R-502", "Mira Okafor")], 2_000).play(&mut carry, &mut office);
    let offer = at_form(&mut carry, &mut office, "Intake R-504", 3_000)
        .await
        .unwrap();
    assert_eq!(
        fills(&offer),
        [
            fill("Owner", "Mira Okafor"),
            fill("Queue", "Facilities desk")
        ]
    );
    let (done, _) = tab(&mut carry, offer, &mut office, 3_100);
    assert!(verified(&done));
    assert_eq!(office.field("Intake R-504", "Owner"), "Mira Okafor");
    assert_eq!(office.field("Intake R-504", "Department"), "Facilities");
    assert_eq!(office.field("Intake R-503", "Owner"), "");
}

#[tokio::test]
async fn owners_that_differ_by_department_stay_quiet() {
    let mut office = desk();
    let mut carry = Coordinator::new(Vec::new());
    intake(
        &[
            ("Intake R-501", "Mira Okafor"),
            ("Intake R-503", "Ola Berg"),
        ],
        1_000,
    )
    .play(&mut carry, &mut office);
    assert!(
        at_form(&mut carry, &mut office, "Intake R-504", 3_000)
            .await
            .is_none()
    );
    assert!(office.log().is_empty());
}

#[tokio::test]
async fn an_unlabelled_note_body_is_not_learned() {
    let mut office = desk();
    let mut carry = Coordinator::new(Vec::new());
    let body = |vendor: &str| Edit::Field {
        label: None,
        role: Some("AXTextArea".into()),
        before: String::new(),
        after: format!("Vendor: {vendor}"),
    };
    let noticed = Tape::default()
        .change(
            1_000,
            TEXTEDIT,
            Some("Atlas Paper.txt"),
            body("Atlas Paper"),
        )
        .change(2_000, TEXTEDIT, Some("Harbor Ink.txt"), body("Harbor Ink"))
        .play(&mut carry, &mut office);
    assert_eq!(noticed, [Noticed::Rejected; 2]);
    assert!(carry.history().is_empty());
}
