use carry_observation::{
    capture::{Change, Observation},
    loan_trigger::{LoanReminderDecision, LoanReminderTrigger},
};

const NEW: &str = include_str!("fixtures/loan/new-reminder.ndjson");
const EXISTING: &str = include_str!("fixtures/loan/existing-reminder.ndjson");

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

    fn decisions(self) -> Vec<LoanReminderDecision> {
        let mut rule = LoanReminderTrigger::default();
        self.0
            .iter()
            .filter_map(|event| rule.ingest(event))
            .collect()
    }

    fn should_hold(self) {
        assert_eq!(self.decisions(), []);
    }
}

#[test]
fn new_reminder_triggers_once_with_evidence_despite_repeated_focus() {
    let replay = Replay::load(NEW);

    assert_eq!(
        replay.decisions(),
        [LoanReminderDecision {
            loan_id: "042".into(),
            proposed_title: "Return the demo projector".into(),
            evidence_event_ids: [
                "new-reminder:3".into(),
                "new-reminder:4".into(),
                "new-reminder:7".into()
            ],
        }]
    );
}

#[test]
fn existing_reminder_holds_even_if_title_value_is_empty() {
    Replay::load(EXISTING).should_hold();
}

#[test]
fn switching_to_another_loan_before_leaving_textedit_drops_old_evidence() {
    let mut replay = Replay::load(NEW);
    let mut window = replay.0[2].clone();
    if let Change::WindowFocused { title, .. } = &mut window.change {
        *title = Some("Loan 043".into());
    }
    replay.0.insert(4, window);
    for (index, event) in replay.0.iter_mut().enumerate() {
        event.sequence = index as u64 + 1;
    }

    replay.should_hold();
}

#[test]
fn accessibility_loss_discards_the_handoff() {
    let mut replay = Replay::load(NEW);
    replay.0[5].change = Change::AccessibilityPermission { granted: false };
    replay.0[6].change = Change::AccessibilityPermission { granted: true };

    replay.should_hold();
}

#[test]
fn expired_or_incomplete_context_holds() {
    let mut delayed = Replay::load(NEW);
    for event in &mut delayed.0[4..] {
        event.observed_at_ms += 31_000;
        event.captured_at_ms += 31_000;
    }
    delayed.should_hold();

    let mut gap = Replay::load(NEW);
    gap.0.remove(5);
    gap.should_hold();

    let mut missing_value = Replay::load(NEW);
    for event in &mut missing_value.0[6..] {
        if let Change::ElementFocused {
            element: Some(element),
            ..
        } = &mut event.change
        {
            element.value = None;
        }
    }
    missing_value.should_hold();
}
