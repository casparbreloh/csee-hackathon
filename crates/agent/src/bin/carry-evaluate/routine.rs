use super::{Action, Assessment, Evaluation};
use carry_agent::{Change, Matcher, RoutineCase, Target, Trace};

fn target(change: &Change) -> (&str, &Target) {
    (&change.app, &change.target)
}

pub async fn replay(case: RoutineCase, matcher: Matcher<'_>) -> Evaluation {
    let RoutineCase {
        context,
        expected,
        source_id,
    } = case;
    let (decision, trace) = Trace::decide_routine(matcher, &context).await;
    let action = if expected.is_none() {
        Action::Wait
    } else {
        Action::Preview
    };
    let assessment = decision.map_err(|error| error.to_string()).map(|preview| {
        let actual = if preview.is_some() {
            Action::Preview
        } else {
            Action::Wait
        };
        let correct = match (preview, &expected) {
            (None, None) => true,
            (Some(offer), Some(plan)) => {
                source_id
                    .as_deref()
                    .is_none_or(|id| id == offer.source_id())
                    && offer.changes_at(&context).is_some_and(|changes| {
                        changes
                            .iter()
                            .map(target)
                            .eq(plan.changes.iter().map(target))
                    })
            }
            _ => false,
        };
        Assessment {
            action: actual,
            decision_correct: correct,
            unwanted_interruption: (action == Action::Wait).then_some(!correct),
            outcome: None,
            outcome_correct: None,
        }
    });
    Evaluation {
        name: "routine",
        action,
        outcome: None,
        kind: context.target_kind(),
        trace,
        assessment,
    }
}
