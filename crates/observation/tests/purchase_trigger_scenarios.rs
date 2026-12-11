use carry_observation::{
    capture::{Change, Observation, Selection},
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

    fn through(mut self, observed_at_ms: u64) -> Self {
        let end = self
            .0
            .partition_point(|event| event.observed_at_ms <= observed_at_ms);
        self.0.truncate(end);
        self
    }

    fn set_selection(&mut self, index: usize, state: Selection) {
        let Change::SelectionChanged { selection, .. } = &mut self.0[index].change else {
            panic!("expected a selection event at index {index}");
        };
        *selection = state;
    }

    fn insert_selection(&mut self, index: usize, state: Selection) {
        self.0.insert(index, self.0[index - 1].clone());
        self.set_selection(index, state);
        for (index, event) in self.0.iter_mut().enumerate() {
            event.sequence = index as u64 + 1;
            event.event_id = format!("{}:{}", event.session_id, event.sequence);
        }
    }

    fn decisions(self) -> Vec<PurchaseDecision> {
        let mut rule = PurchaseTrigger::default();
        self.0
            .iter()
            .filter_map(|event| rule.ingest(event))
            .collect()
    }

    #[track_caller]
    fn should_hold(self) {
        assert!(self.decisions().is_empty());
    }

    #[track_caller]
    fn should_trigger_for_matching_request(self) {
        assert_eq!(
            self.decisions(),
            [PurchaseDecision {
                request_id: "P-104".into(),
                filename: "P-104.txt".into(),
                evidence_event_ids: ["purchase-match:3".into(), "purchase-match:6".into()],
            }]
        );
    }
}

#[test]
fn offline_replay_holds_before_the_match_and_triggers_when_it_becomes_visible() {
    Replay::load(MATCH).through(1_400).should_hold();
    Replay::load(MATCH)
        .through(1_500)
        .should_trigger_for_matching_request();
}

#[test]
fn matching_new_file_selection_triggers_once_with_both_selection_events() {
    let mut replay = Replay::load(MATCH);
    let mut repeated = replay.0.last().unwrap().clone();
    repeated.sequence += 1;
    repeated.event_id = "purchase-match:7".into();
    replay.0.push(repeated);

    replay.should_trigger_for_matching_request();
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
fn unreadable_finder_snapshot_does_not_establish_a_baseline() {
    let mut replay = Replay::load(MATCH);
    replay.set_selection(4, Selection::Unknown);

    replay.should_hold();
}

#[test]
fn unreadable_finder_snapshot_clears_the_previous_baseline() {
    let mut replay = Replay::load(MATCH);
    replay.insert_selection(5, Selection::Unknown);

    replay.should_hold();
}

#[test]
fn confirmed_empty_finder_selection_establishes_a_baseline() {
    let mut replay = Replay::load(MATCH);
    replay.set_selection(4, Selection::Empty);

    assert_eq!(replay.decisions().len(), 1);
}

#[test]
fn ambiguous_numbers_selection_clears_the_request() {
    let mut replay = Replay::load(MATCH);
    replay.insert_selection(3, Selection::Unknown);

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
