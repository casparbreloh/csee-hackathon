use carry_agent::{Action, Proposal};
use carry_observation::Activity;
use serde::Deserialize;
use std::collections::HashSet;

#[derive(Deserialize)]
struct PreviewContext {
    demonstration: Vec<Activity>,
}

#[derive(Deserialize)]
struct Scenario {
    context: PreviewContext,
    expected: Proposal,
}

fn scenario(source: &str) -> Scenario {
    serde_json::from_str(source).unwrap()
}

#[test]
fn invoice_offer_names_the_branch_reason_and_alternative() {
    let case = scenario(include_str!("fixtures/invoice.json"));
    let Proposal::Offer(plan) = case.expected else {
        panic!("expected an offer")
    };
    let items: HashSet<_> = case
        .context
        .demonstration
        .iter()
        .map(|event| &event.item)
        .collect();
    assert_eq!(plan.runs, items.len());
    assert_eq!(
        plan.action.title(),
        "Schedule follow-up for INV-311 on 2026-12-17"
    );
    assert!(plan.reason.contains("16 December"));
    let alternative = plan.alternative.expect("a reminder alternative");
    assert!(matches!(alternative, Action::Remind { .. }));
    assert_eq!(alternative.item(), plan.action.item());
}

#[test]
fn invoice_partial_payment_asks_with_short_options() {
    let case = scenario(include_str!("fixtures/invoice-partial.json"));
    let Proposal::Ask(question) = case.expected else {
        panic!("expected a question")
    };
    assert!(!question.question.is_empty());
    assert!((2..=3).contains(&question.options.len()));
}

#[test]
fn proposals_round_trip_through_json() {
    for source in [
        include_str!("fixtures/invoice.json"),
        include_str!("fixtures/invoice-partial.json"),
    ] {
        let expected = scenario(source).expected;
        let json = serde_json::to_value(&expected).unwrap();
        assert_eq!(serde_json::from_value::<Proposal>(json).unwrap(), expected);
    }
}
