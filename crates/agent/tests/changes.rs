mod support;

use carry_agent::{Applied, Decision, Offer, Outcome, Proposal, PurchaseDesk, Request};
use serde_json::json;
use std::{cell::RefCell, rc::Rc};

type Log = Rc<RefCell<Vec<String>>>;

#[derive(Clone, Copy)]
enum Behaviour {
    Works,
    Changed,
    Unreadable,
    Broken,
}

struct Desk {
    app: &'static str,
    behaviour: Behaviour,
    queue: String,
    log: Log,
}

impl Desk {
    fn new(app: &'static str, behaviour: Behaviour, log: &Log) -> Self {
        Self {
            app,
            behaviour,
            queue: "Intake".into(),
            log: log.clone(),
        }
    }
}

impl PurchaseDesk for Desk {
    type Error = String;

    fn move_if_current(&mut self, expected: &Request, destination: &str) -> Result<bool, String> {
        self.log.borrow_mut().push(format!("{} move", self.app));
        match self.behaviour {
            Behaviour::Broken => Err(format!("{} unavailable", self.app)),
            Behaviour::Changed => Ok(false),
            Behaviour::Works | Behaviour::Unreadable => {
                if expected.id != "P-104" || self.queue != expected.queue {
                    return Ok(false);
                }
                self.queue = destination.into();
                Ok(true)
            }
        }
    }

    fn read_request(&mut self, id: &str) -> Result<Option<Request>, String> {
        self.log.borrow_mut().push(format!("{} read", self.app));
        Ok(match self.behaviour {
            Behaviour::Unreadable => None,
            _ => Some(Request {
                id: id.into(),
                queue: self.queue.clone(),
            }),
        })
    }
}

async fn offer() -> Offer {
    let choice = json!({"kind": "offer", "source_id": "P-103"});
    match support::decision(&support::context(), choice).await {
        Decision::Offer(offer) => offer,
        other => panic!("expected an offer, got {other:?}"),
    }
}

async fn run(numbers: Behaviour, finder: Behaviour) -> (Vec<Applied<String>>, Vec<String>) {
    let log = Log::default();
    let mut first = Desk::new("Numbers", numbers, &log);
    let mut second = Desk::new("Finder", finder, &log);
    let applied = offer().await.accept_each(&mut [&mut first, &mut second]);
    let calls = log.borrow().clone();
    (applied, calls)
}

#[test]
fn a_plan_lists_every_change_in_order() {
    let source = include_str!("fixtures/p104-two-changes.json");
    let scenario: serde_json::Value = serde_json::from_str(source).unwrap();
    let Proposal::Offer(plan) = serde_json::from_value(scenario["expected"].clone()).unwrap()
    else {
        panic!("expected an offer")
    };
    let apps: Vec<_> = plan
        .changes
        .iter()
        .map(|change| change.app.as_str())
        .collect();
    assert_eq!(apps, ["Numbers", "Finder"]);
    assert_eq!(plan.changes[1].summary, "Move P-104.txt to Vendor review");
    let json = serde_json::to_value(Proposal::Offer(plan.clone())).unwrap();
    assert_eq!(json, scenario["expected"]);
}

#[tokio::test]
async fn each_change_is_made_in_order_and_verified_by_its_own_read() {
    let (applied, calls) = run(Behaviour::Works, Behaviour::Works).await;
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
            "Numbers move",
            "Numbers read",
            "Finder move",
            "Finder read",
            "Numbers read"
        ]
    );
}

#[tokio::test]
async fn a_changed_first_item_stops_before_the_second_app_is_touched() {
    let (applied, calls) = run(Behaviour::Changed, Behaviour::Works).await;
    assert_eq!(
        applied,
        [Applied::Outcome(Outcome::ContextChanged), Applied::Skipped]
    );
    assert_eq!(calls, ["Numbers move"]);
}

#[tokio::test]
async fn an_unconfirmed_change_is_reported_against_its_own_app() {
    let (applied, calls) = run(Behaviour::Works, Behaviour::Unreadable).await;
    assert_eq!(
        calls,
        [
            "Numbers move",
            "Numbers read",
            "Finder move",
            "Finder read",
            "Numbers read"
        ]
    );
    assert_eq!(
        applied,
        [
            Applied::Outcome(Outcome::Verified),
            Applied::Outcome(Outcome::Unverified)
        ]
    );
    let (applied, calls) = run(Behaviour::Unreadable, Behaviour::Works).await;
    assert_eq!(
        applied,
        [Applied::Outcome(Outcome::Unverified), Applied::Skipped]
    );
    assert_eq!(calls, ["Numbers move", "Numbers read"]);
}

#[tokio::test]
async fn an_adapter_error_is_kept_with_the_change_that_failed() {
    let (applied, calls) = run(Behaviour::Works, Behaviour::Broken).await;
    assert_eq!(
        calls,
        [
            "Numbers move",
            "Numbers read",
            "Finder move",
            "Numbers read"
        ]
    );
    assert_eq!(
        applied,
        [
            Applied::Outcome(Outcome::Verified),
            Applied::Failed("Finder unavailable".into())
        ]
    );
    let (applied, _) = run(Behaviour::Broken, Behaviour::Works).await;
    assert_eq!(
        applied,
        [
            Applied::Failed("Numbers unavailable".into()),
            Applied::Skipped
        ]
    );
}
