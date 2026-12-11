use carry_agent::{Change, Context, Plan, Proposal};
use carry_observation::Activity;

fn plan() -> Plan {
    let source = include_str!("fixtures/p104-two-changes.json");
    let scenario: serde_json::Value = serde_json::from_str(source).unwrap();
    match serde_json::from_value(scenario["expected"].clone()).unwrap() {
        Proposal::Offer(plan) => plan,
        _ => panic!("expected an offer"),
    }
}

fn run(item: &str, activity: &str) -> Activity {
    Activity {
        time_ms: 0,
        app: "Numbers".into(),
        item: item.into(),
        activity: activity.into(),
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
        demonstration: vec![
            run("P-100", "Atlas Paper, New vendor → Vendor review"),
            run("P-101", "Studio West, Renewal → Purchasing"),
            run("P-102", "Pacific Press, Renewal → Purchasing"),
            run("P-103", "Beacon Labs, New vendor → Vendor review"),
            run(
                "P-103",
                "Opened the request again, then moved it to vendor review",
            ),
        ],
        recent: vec![],
        selected: None,
    };
    assert_eq!(context.runs(), 4);
    assert_eq!(context.runs_to("Vendor review"), 2);
    assert_eq!(context.runs_to("Purchasing"), 2);
    assert_eq!(context.runs_to("Approved"), 0);
    assert_eq!(context.runs_to("  "), 0);
}
