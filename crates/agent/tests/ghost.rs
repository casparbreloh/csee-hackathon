use carry_agent::{Change, Plan, Proposal, Target};
use serde_json::{Value, json};

fn proposal() -> Value {
    let source = include_str!("fixtures/p104-two-changes.json");
    let mut scenario: Value = serde_json::from_str(source).unwrap();
    scenario["expected"].take()
}

fn plan() -> Plan {
    let Proposal::Offer(plan) = serde_json::from_value(proposal()).unwrap() else {
        panic!("expected an offer")
    };
    plan
}

#[test]
fn the_queue_cell_is_ghosted_alongside_the_file_move() {
    let plan = plan();
    let (ghost, also) = plan.in_place().expect("a value to show in place");
    assert_eq!(ghost.app, "Numbers");
    let Target::Cells { table, row, values } = &ghost.target else {
        panic!("expected cells")
    };
    assert_eq!(table, "Purchase requests");
    assert_eq!(row, "P-104");
    let [cell] = values.as_slice() else {
        panic!("expected only D6")
    };
    assert_eq!(cell.column, "Queue");
    assert_eq!(cell.value, "Vendor review");
    assert_eq!(cell.before.as_deref(), Some(""));
    assert!(!cell.guessed);
    assert_eq!(also, [&plan.changes[1]]);
    let Target::File { name, from, to } = &also[0].target else {
        panic!("expected a file move")
    };
    assert_eq!(name, "P-104.txt");
    assert_eq!(from, "Intake");
    assert_eq!(to, "Vendor review");
}

#[test]
fn a_file_alone_has_no_ghost() {
    let mut plan = plan();
    plan.changes.remove(0);
    assert!(plan.in_place().is_none());
}

#[test]
fn text_keeps_prior_values_and_uncertainty_per_field() {
    let change = json!({
        "app": "Mail", "summary": "Draft a reply",
        "target": {"kind": "text", "fields": [
            {"label": "Subject", "before": "Draft", "value": "Re: P-104"},
            {"label": "Body", "value": "Ready for review", "guessed": true}
        ]}
    });
    let parsed: Change = serde_json::from_value(change.clone()).unwrap();
    assert_eq!(serde_json::to_value(&parsed).unwrap(), change);
    let mut plan = plan();
    plan.changes.remove(0);
    plan.changes.push(parsed);
    let (text, also) = plan.in_place().unwrap();
    let Target::Text { fields } = &text.target else {
        panic!("expected text")
    };
    assert!(!fields[0].guessed);
    assert!(fields[1].guessed);
    assert_eq!(fields[1].before, None);
    assert_eq!(also, [&plan.changes[0]]);
}

#[test]
fn a_preview_rejects_missing_or_hidden_target_data() {
    let mut legacy = proposal();
    legacy["changes"][0] =
        json!({"app": "Numbers", "summary": "Set queue", "value": "Vendor review"});
    assert!(serde_json::from_value::<Proposal>(legacy).is_err());
    for (path, key, invalid) in [
        ("/changes/0", "value", json!("Other")),
        ("/changes/0/target", "fields", json!([])),
        ("/changes/0/target/values/0", "guessed_value", json!(true)),
        ("/changes/0/target/values/0", "guessed", json!("false")),
        ("/changes/1/target", "guessed", json!(true)),
        ("/changes/1/target", "to", Value::Null),
    ] {
        let mut expected = proposal();
        expected.pointer_mut(path).unwrap()[key] = invalid;
        assert!(
            serde_json::from_value::<Proposal>(expected).is_err(),
            "{path}/{key}"
        );
    }
    let text = json!({
        "app": "Mail", "summary": "Reply",
        "target": {"kind": "text", "fields": [
            {"label": "Subject", "value": "Review", "guessed_value": true}
        ]}
    });
    assert!(serde_json::from_value::<Change>(text).is_err());
}

#[test]
fn targets_cannot_hide_outside_a_change() {
    let target = proposal()["changes"][1]["target"].clone();
    for mut expected in [
        proposal(),
        json!({"kind": "ask", "question": "Which queue?"}),
        json!({"kind": "wait"}),
    ] {
        expected["target"] = target.clone();
        assert!(serde_json::from_value::<Proposal>(expected).is_err());
    }
    let mut expected = proposal();
    expected["action"]["target"] = target;
    assert!(serde_json::from_value::<Proposal>(expected).is_err());
}
