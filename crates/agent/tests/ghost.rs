use carry_agent::{Change, Plan, Proposal};

fn plan() -> Plan {
    let source = include_str!("fixtures/p104-two-changes.json");
    let scenario: serde_json::Value = serde_json::from_str(source).unwrap();
    match serde_json::from_value(scenario["expected"].clone()).unwrap() {
        Proposal::Offer(plan) => plan,
        _ => panic!("expected an offer"),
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
