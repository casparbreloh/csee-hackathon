use carry_agent::{Change, Context, Demonstration, Plan, Proposal, Request};
use carry_observation::Activity;

fn plan() -> Plan {
    let source = include_str!("fixtures/p104-two-changes.json");
    let scenario: serde_json::Value = serde_json::from_str(source).unwrap();
    match serde_json::from_value(scenario["expected"].clone()).unwrap() {
        Proposal::Offer(plan) => plan,
        _ => panic!("expected an offer"),
    }
}

fn run(item: &str, queue: &str) -> Demonstration {
    Demonstration {
        events: vec![Activity {
            time_ms: 0,
            app: "Numbers".into(),
            item: item.into(),
            activity: "Set the queue".into(),
        }],
        result: Request {
            id: item.into(),
            queue: queue.into(),
        },
    }
}

#[test]
fn the_first_in_place_value_is_ghosted_and_the_other_changes_are_listed() {
    let plan = plan();
    let (ghost, also) = plan.in_place().expect("a value to show in place");
    assert_eq!(ghost.app, "Numbers");
    assert_eq!(ghost.value.as_deref(), Some("Vendor review"));
    let also: Vec<_> = also.iter().map(|change| change.app.as_str()).collect();
    assert_eq!(also, ["Finder"]);
}

#[test]
fn a_plan_that_fills_nothing_in_place_has_no_ghost() {
    let mut plan = plan();
    plan.changes = vec![Change {
        app: "Finder".into(),
        summary: "Move P-104.txt to Vendor review".into(),
        value: None,
    }];
    assert!(plan.in_place().is_none());
}

#[test]
fn only_demonstrated_runs_that_reached_the_destination_count() {
    let context = Context {
        demonstrations: vec![
            run("P-100", "Vendor review"),
            run("P-101", "Purchasing"),
            run("P-102", "Purchasing"),
            run("P-103", "Vendor review"),
            run("P-103", " vendor review "),
        ],
        recent: vec![],
        selected: None,
        destinations: vec!["Vendor review".into(), "Purchasing".into()],
    };
    assert_eq!(context.runs_to("Vendor review"), 2);
    assert_eq!(context.runs_to("Purchasing"), 2);
    assert_eq!(context.runs_to("Approved"), 0);
    assert_eq!(context.runs_to("  "), 0);
}
