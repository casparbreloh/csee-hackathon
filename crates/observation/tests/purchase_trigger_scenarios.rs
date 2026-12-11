use carry_observation::{
    capture::{Change, Observation},
    purchase_trigger::{PurchaseDecision, PurchaseTrigger},
};

const MATCH: &str = include_str!("fixtures/purchase/match.ndjson");
const MISMATCH: &str = include_str!("fixtures/purchase/mismatch.ndjson");

struct Replay(Vec<Observation>);

impl Replay {
    fn load(ndjson: &str) -> Self {
        Self(
            ndjson
                .lines()
                .map(|line| serde_json::from_str(line).unwrap())
                .collect(),
        )
    }

    fn decisions(self) -> Vec<PurchaseDecision> {
        let mut rule = PurchaseTrigger::default();
        self.0
            .iter()
            .filter_map(|event| rule.ingest(event))
            .collect()
    }

    fn should_hold(self) {
        assert!(self.decisions().is_empty());
    }
}

#[test]
fn matching_new_file_selection_triggers_once_with_both_selection_events() {
    let mut replay = Replay::load(MATCH);
    let mut repeated = replay.0.last().unwrap().clone();
    repeated.sequence += 1;
    repeated.event_id = "purchase-match:7".into();
    replay.0.push(repeated);

    assert_eq!(
        replay.decisions(),
        [PurchaseDecision {
            request_id: "P-104".into(),
            filename: "P-104.txt".into(),
            evidence_event_ids: ["purchase-match:3".into(), "purchase-match:6".into()],
        }]
    );
}

#[test]
fn selecting_a_different_file_holds() {
    Replay::load(MISMATCH).should_hold();
}

#[test]
fn a_preselected_matching_file_is_not_a_new_selection() {
    let mut replay = Replay::load(MATCH);
    replay.0[4].change = replay.0[5].change.clone();

    replay.should_hold();
}

#[test]
fn ambiguous_numbers_selection_clears_the_request() {
    let mut replay = Replay::load(MATCH);
    let mut cleared = replay.0[2].clone();
    if let Change::SelectionChanged { value, .. } = &mut cleared.change {
        *value = None;
    }
    replay.0.insert(3, cleared);
    for (index, event) in replay.0.iter_mut().enumerate() {
        event.sequence = index as u64 + 1;
    }

    replay.should_hold();
}

#[test]
fn stale_or_missing_evidence_holds() {
    let mut delayed = Replay::load(MATCH);
    for event in &mut delayed.0[3..] {
        event.observed_at_ms += 31_000;
    }
    delayed.should_hold();

    let mut gap = Replay::load(MATCH);
    gap.0.remove(4);
    gap.should_hold();
}
