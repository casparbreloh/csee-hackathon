use carry_observation::{
    capture::{Change, Observation, Selection},
    purchase_trigger::{
        PurchaseDecision, PurchaseHold, PurchaseHoldReason, PurchaseOutcome, PurchaseTrigger,
        TriggerCandidate,
    },
    request_profiles::RequestProfiles,
};

const MATCH: &str = include_str!("fixtures/purchase/match.ndjson");
const LIVE_LOOP_HANDOFF: &str = include_str!("fixtures/purchase/live-loop-handoff.ndjson");
const MISMATCH: &str = include_str!("fixtures/purchase/mismatch.ndjson");

#[derive(Default)]
struct FakeConsumer(Vec<TriggerCandidate>);

impl FakeConsumer {
    fn receive(&mut self, candidate: TriggerCandidate) {
        self.0.push(candidate);
    }

    #[track_caller]
    fn should_receive_one_candidate_with_original_evidence(&self) {
        let [candidate] = self.0.as_slice() else {
            panic!("expected one candidate, received {}", self.0.len());
        };
        assert_eq!(candidate.schema_version, 1);
        assert_eq!(candidate.workflow_id, "numbers-to-finder");
        assert_eq!(candidate.workflow_version, 1);
        assert_eq!(candidate.request_id, "P-104");
        assert_eq!(
            candidate.evidence_event_ids,
            ["purchase-match:3", "purchase-match:6"]
        );
    }

    #[track_caller]
    fn should_receive_handoffs(&self, expected: &[(&str, [&str; 2], u64)]) {
        let actual: Vec<_> = self
            .0
            .iter()
            .map(|candidate| {
                (
                    candidate.request_id.as_str(),
                    candidate.evidence_event_ids.each_ref().map(String::as_str),
                    candidate.expires_at_ms,
                )
            })
            .collect();
        assert_eq!(actual, expected);
    }

    #[track_caller]
    fn should_receive_nothing(&self) {
        assert!(self.0.is_empty());
    }

    #[track_caller]
    fn should_recognize_expiry_at_the_end_of_the_request_window(&self) {
        let [candidate] = self.0.as_slice() else {
            panic!("expected one candidate, received {}", self.0.len());
        };
        assert_eq!(candidate.expires_at_ms, 31_200);
        assert!(!candidate.is_stale_at(31_200));
        assert!(candidate.is_stale_at(31_201));
    }
}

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

    fn repeat_final_selection(&mut self) {
        let mut repeated = self.0.last().unwrap().clone();
        repeated.sequence += 1;
        repeated.event_id = format!("{}:{}", repeated.session_id, repeated.sequence);
        self.0.push(repeated);
    }

    fn receive_final_selection_at(&mut self, time_ms: u64) {
        let event = self.0.last_mut().unwrap();
        event.observed_at_ms = time_ms;
        event.captured_at_ms = time_ms + 1;
    }

    fn reach_request_deadline(&mut self) {
        self.receive_final_selection_at(31_200);
    }

    fn pass_request_deadline(&mut self) {
        self.receive_final_selection_at(31_201);
    }

    fn deliver_to_fake_consumer(&self) -> FakeConsumer {
        let mut trigger = PurchaseTrigger::default();
        let mut consumer = FakeConsumer::default();
        for event in &self.0 {
            trigger.ingest_for_handoff(event, |candidate| consumer.receive(candidate));
        }
        consumer
    }

    fn decisions(&self) -> Vec<PurchaseDecision> {
        self.decisions_with(PurchaseTrigger::default())
    }

    fn decisions_with(&self, mut rule: PurchaseTrigger) -> Vec<PurchaseDecision> {
        self.0
            .iter()
            .filter_map(|event| rule.ingest(event))
            .collect()
    }

    #[track_caller]
    fn should_hold(&self) {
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

    fn should_explain_hold(
        &self,
        observation: usize,
        reason: PurchaseHoldReason,
        evidence: &[usize],
    ) {
        let event = &self.0[observation];
        let mut diagnostic = PurchaseTrigger::default();
        let mut legacy = PurchaseTrigger::default();
        for input in &self.0 {
            let outcome = diagnostic.ingest_with_diagnostics(input);
            let decision = legacy.ingest(input);
            if input.event_id == event.event_id {
                assert_eq!(
                    outcome,
                    PurchaseOutcome::Held(PurchaseHold {
                        reason,
                        observation_event_id: event.event_id.clone(),
                        evidence_event_ids: evidence
                            .iter()
                            .map(|&index| self.0[index].event_id.clone())
                            .collect(),
                    })
                );
                assert!(decision.is_none());
            }
            match outcome {
                PurchaseOutcome::Triggered(actual) => assert_eq!(decision, Some(actual)),
                _ => assert!(decision.is_none()),
            }
        }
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
    replay.repeat_final_selection();

    replay.should_trigger_for_matching_request();
}

#[test]
fn a_match_delivers_one_versioned_candidate_even_if_the_selection_repeats() {
    let mut replay = Replay::load(MATCH);
    replay.repeat_final_selection();

    let consumer = replay.deliver_to_fake_consumer();

    consumer.should_receive_one_candidate_with_original_evidence();
}

#[test]
fn returning_to_numbers_and_switching_requests_keeps_handoff_evidence_separate() {
    let first = (
        "P-104",
        ["live-loop-handoff:3", "live-loop-handoff:6"],
        31_200,
    );
    let second = (
        "P-105",
        ["live-loop-handoff:9", "live-loop-handoff:12"],
        31_800,
    );

    let before_match = Replay::load(LIVE_LOOP_HANDOFF).through(1_400);
    let first_match = Replay::load(LIVE_LOOP_HANDOFF).through(1_500);
    let after_switch = Replay::load(LIVE_LOOP_HANDOFF).through(2_000);
    let after_second_match = Replay::load(LIVE_LOOP_HANDOFF);

    before_match
        .deliver_to_fake_consumer()
        .should_receive_nothing();
    first_match
        .deliver_to_fake_consumer()
        .should_receive_handoffs(&[first]);
    after_switch
        .deliver_to_fake_consumer()
        .should_receive_handoffs(&[first]);
    after_second_match
        .deliver_to_fake_consumer()
        .should_receive_handoffs(&[first, second]);
}

#[test]
fn a_matching_selection_at_the_request_deadline_still_delivers() {
    let mut replay = Replay::load(MATCH);
    replay.reach_request_deadline();

    let consumer = replay.deliver_to_fake_consumer();

    consumer.should_receive_one_candidate_with_original_evidence();
}

#[test]
fn a_mismatched_selection_delivers_no_candidate() {
    let consumer = Replay::load(MISMATCH).deliver_to_fake_consumer();

    consumer.should_receive_nothing();
}

#[test]
fn a_delivered_candidate_expires_at_the_original_request_deadline() {
    let consumer = Replay::load(MATCH).deliver_to_fake_consumer();

    consumer.should_recognize_expiry_at_the_end_of_the_request_window();
}

#[test]
fn numbers_and_finder_follow_updated_profile_selectors() {
    let profile = include_str!("../profiles/purchase.v1.json")
        .replace("Carry Observation Requests", "Fictional Orders")
        .replace(".txt", ".csv");
    let input = MATCH
        .replace("Carry Observation Requests", "Fictional Orders")
        .replace(".txt", ".csv");
    let replay = Replay::load(&input);
    let rule = PurchaseTrigger::with_profiles(RequestProfiles::from_json(&profile).unwrap());

    assert_eq!(
        replay.decisions_with(rule),
        [PurchaseDecision {
            request_id: "P-104".into(),
            filename: "P-104.csv".into(),
            evidence_event_ids: ["purchase-match:3".into(), "purchase-match:6".into()],
        }]
    );
    replay.should_hold();
}

#[test]
fn selecting_a_different_file_holds() {
    let replay = Replay::load(MISMATCH);

    replay.should_explain_hold(5, PurchaseHoldReason::IdMismatch, &[2, 4]);
    replay.should_hold();
}

#[test]
fn a_preselected_matching_file_is_not_a_new_selection() {
    let mut replay = Replay::load(MATCH);
    replay.0[4].change = replay.0[5].change.clone();

    replay.should_explain_hold(4, PurchaseHoldReason::AlreadySelectedMatchingFile, &[2]);
    replay.should_explain_hold(5, PurchaseHoldReason::AlreadySelectedMatchingFile, &[2, 4]);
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

    replay.should_explain_hold(5, PurchaseHoldReason::UnknownSelection, &[2]);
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

    replay.should_explain_hold(3, PurchaseHoldReason::UnknownSelection, &[]);
    replay.should_hold();
}

#[test]
fn an_expired_request_cannot_trigger_on_a_new_matching_file() {
    let mut replay = Replay::load(MATCH);
    replay.pass_request_deadline();

    let consumer = replay.deliver_to_fake_consumer();

    replay.should_explain_hold(5, PurchaseHoldReason::ExpiredRequest, &[2]);
    replay.should_hold();
    consumer.should_receive_nothing();
}

#[test]
fn a_stream_gap_clears_the_request_and_baseline() {
    let mut replay = Replay::load(MATCH);
    replay.insert_selection(5, Selection::Empty);
    replay.0.remove(5);

    replay.should_explain_hold(5, PurchaseHoldReason::StreamGap, &[4]);
    replay.should_hold();
}

#[test]
fn a_mismatch_does_not_prevent_a_later_match() {
    let mut replay = Replay::load(MATCH);
    replay.set_selection(4, Selection::Empty);
    replay.insert_selection(5, Selection::Selected("P-105.txt".into()));

    replay.should_explain_hold(5, PurchaseHoldReason::IdMismatch, &[2, 4]);
    assert_eq!(replay.decisions().len(), 1);
}
