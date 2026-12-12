use carry_agent::{
    Adapter, Applied, Cell, Change, Field, Outcome, Plan, Proposal, Target, execute,
};
use std::{cell::RefCell, rc::Rc};

type Log = Rc<RefCell<Vec<String>>>;

#[derive(Clone, Copy, PartialEq)]
enum Behaviour {
    Works,
    Stale,
    Refuses,
    Unreadable,
    ReadError,
    Reverts,
    Broken,
}

struct Fake {
    name: &'static str,
    behaviour: Behaviour,
    written: bool,
    reads: usize,
    log: Log,
}

impl Fake {
    fn new(name: &'static str, behaviour: Behaviour, log: &Log) -> Self {
        Self {
            name,
            behaviour,
            written: false,
            reads: 0,
            log: log.clone(),
        }
    }
}

impl Adapter for Fake {
    type Error = String;

    fn current(&mut self, _: &Change) -> Result<bool, String> {
        self.log.borrow_mut().push(format!("{} current", self.name));
        Ok(self.behaviour != Behaviour::Stale)
    }

    fn apply(&mut self, _: &Change) -> Result<bool, String> {
        self.log.borrow_mut().push(format!("{} apply", self.name));
        match self.behaviour {
            Behaviour::Broken => Err(format!("{} unavailable", self.name)),
            Behaviour::Refuses => Ok(false),
            _ => {
                self.written = true;
                Ok(true)
            }
        }
    }

    fn holds(&mut self, _: &Change) -> Result<bool, String> {
        self.log.borrow_mut().push(format!("{} holds", self.name));
        self.reads += 1;
        Ok(self.written
            && match self.behaviour {
                Behaviour::Unreadable => false,
                Behaviour::ReadError => return Err("read failed".into()),
                Behaviour::Reverts => self.reads == 1,
                _ => true,
            })
    }
}

fn changes() -> Vec<Change> {
    let source = include_str!("fixtures/p104-two-changes.json");
    let scenario: serde_json::Value = serde_json::from_str(source).unwrap();
    match serde_json::from_value(scenario["expected"].clone()).unwrap() {
        Proposal::Offer(plan) => plan.changes,
        _ => panic!("expected an offer"),
    }
}

fn run(numbers: Behaviour, finder: Behaviour) -> (Vec<Applied<String>>, Vec<String>) {
    let log = Log::default();
    let changes = changes();
    let mut first = Fake::new("Numbers", numbers, &log);
    let mut second = Fake::new("Finder", finder, &log);
    let applied = execute(&mut [
        (&changes[0], &mut first as &mut dyn Adapter<Error = String>),
        (&changes[1], &mut second),
    ]);
    let calls = log.borrow().clone();
    (applied, calls)
}

#[test]
fn typed_changes_round_trip_with_their_targets() {
    let source = include_str!("fixtures/p104-two-changes.json");
    let scenario: serde_json::Value = serde_json::from_str(source).unwrap();
    let plan: Proposal = serde_json::from_value(scenario["expected"].clone()).unwrap();
    assert_eq!(serde_json::to_value(&plan).unwrap(), scenario["expected"]);
    let changes = changes();
    assert_eq!(
        changes[0].target,
        Target::Cells {
            table: "Purchase requests".into(),
            row: "P-104".into(),
            values: vec![Cell {
                column: "Queue".into(),
                value: "Vendor review".into(),
                before: Some(String::new()),
                guessed: false,
            }],
        }
    );
    assert_eq!(
        changes[1].target,
        Target::File {
            name: "P-104.txt".into(),
            from: "Intake".into(),
            to: "Vendor review".into(),
        }
    );
}

#[test]
fn every_change_is_rechecked_before_any_write_then_applied_read_and_reread() {
    let (applied, calls) = run(Behaviour::Works, Behaviour::Works);
    assert_eq!(
        applied,
        [
            Applied::Outcome(Outcome::Verified),
            Applied::Outcome(Outcome::Verified)
        ]
    );
    assert_eq!(
        calls,
        [
            "Numbers current",
            "Finder current",
            "Numbers apply",
            "Numbers holds",
            "Finder apply",
            "Finder holds",
            "Numbers holds"
        ]
    );
}

#[test]
fn a_stale_later_change_means_nothing_is_written() {
    let (applied, calls) = run(Behaviour::Works, Behaviour::Stale);
    assert_eq!(
        applied,
        [Applied::Skipped, Applied::Outcome(Outcome::ContextChanged)]
    );
    assert_eq!(calls, ["Numbers current", "Finder current"]);
}

#[test]
fn a_write_refused_as_no_longer_current_stops_the_rest() {
    let (applied, calls) = run(Behaviour::Refuses, Behaviour::Works);
    assert_eq!(
        applied,
        [Applied::Outcome(Outcome::ContextChanged), Applied::Skipped]
    );
    assert_eq!(
        calls,
        ["Numbers current", "Finder current", "Numbers apply"]
    );
}

#[test]
fn an_earlier_change_that_reverts_is_not_reported_as_verified() {
    let (applied, _) = run(Behaviour::Reverts, Behaviour::Works);
    assert_eq!(
        applied,
        [
            Applied::Outcome(Outcome::Unverified),
            Applied::Outcome(Outcome::Verified)
        ]
    );
}

#[test]
fn a_later_failure_rechecks_only_the_verified_prefix_without_retrying() {
    let changes = changes();
    for (failure, expected) in [
        (
            Behaviour::Refuses,
            Applied::Outcome(Outcome::ContextChanged),
        ),
        (Behaviour::Broken, Applied::Failed("C unavailable".into())),
        (Behaviour::Unreadable, Applied::Outcome(Outcome::Unverified)),
        (Behaviour::ReadError, Applied::Outcome(Outcome::Unverified)),
    ] {
        let log = Log::default();
        let applied = execute(&mut [
            (&changes[0], &mut Fake::new("A", Behaviour::Reverts, &log)),
            (&changes[0], &mut Fake::new("B", Behaviour::Works, &log)),
            (&changes[1], &mut Fake::new("C", failure, &log)),
            (&changes[1], &mut Fake::new("D", Behaviour::Works, &log)),
        ]);
        assert_eq!(
            applied,
            [
                Applied::Outcome(Outcome::Unverified),
                Applied::Outcome(Outcome::Verified),
                expected,
                Applied::Skipped,
            ]
        );
        let mut calls = vec![
            "A current",
            "B current",
            "C current",
            "D current",
            "A apply",
            "A holds",
            "B apply",
            "B holds",
            "C apply",
        ];
        if matches!(failure, Behaviour::Unreadable | Behaviour::ReadError) {
            calls.push("C holds");
        }
        calls.extend(["A holds", "B holds"]);
        assert_eq!(*log.borrow(), calls);
    }
}

#[test]
fn an_unconfirmed_or_failed_change_is_reported_against_its_own_app() {
    let (applied, _) = run(Behaviour::Works, Behaviour::Unreadable);
    assert_eq!(
        applied,
        [
            Applied::Outcome(Outcome::Verified),
            Applied::Outcome(Outcome::Unverified)
        ]
    );
    let (applied, calls) = run(Behaviour::Broken, Behaviour::Works);
    assert_eq!(
        applied,
        [
            Applied::Failed("Numbers unavailable".into()),
            Applied::Skipped
        ]
    );
    assert_eq!(
        calls,
        ["Numbers current", "Finder current", "Numbers apply"]
    );
}

#[test]
fn the_first_cell_or_text_change_is_previewed_in_place() {
    let plan = |changes: Vec<Change>| Plan {
        action: carry_agent::Action::Route {
            item: "P-104".into(),
            destination: "Vendor review".into(),
        },
        reason: String::new(),
        runs: 0,
        alternative: None,
        changes,
    };
    let mut changes = changes();
    let with_cells = plan(changes.clone());
    let (shown, also) = with_cells.in_place().unwrap();
    assert_eq!(shown.app, "Numbers");
    assert_eq!(also.len(), 1);
    changes.reverse();
    changes[1].target = Target::Text {
        fields: vec![Field {
            label: "Message".into(),
            value: "Thanks, the remaining half is due Friday.".into(),
            before: None,
            guessed: true,
        }],
    };
    let with_text = plan(changes);
    assert_eq!(with_text.in_place().unwrap().0.app, "Numbers");
    assert!(
        plan(vec![with_text.changes[0].clone()])
            .in_place()
            .is_none()
    );
}
