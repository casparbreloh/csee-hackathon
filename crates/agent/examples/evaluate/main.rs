mod cases;

use carry_agent::{Decision, DecisionError, Langfuse, OpenAI, Outcome, Trace, model_name};
use cases::{Action, Case, cases};
use serde::Serialize;
use serde_json::json;
use std::error::Error;

#[derive(Serialize)]
struct Assessment {
    action: Action,
    outcome: Option<Outcome>,
    decision_correct: bool,
    outcome_correct: Option<bool>,
    unwanted_interruption: Option<bool>,
}

impl Assessment {
    fn passed(&self) -> bool {
        self.decision_correct && self.outcome_correct != Some(false)
    }

    fn scores(&self) -> Vec<(&'static str, f64)> {
        let mut scores = vec![("decision_correct", f64::from(self.decision_correct))];
        if matches!(self.action, Action::Offer(_)) {
            scores.push(("wrong_offer", f64::from(!self.decision_correct)));
        }
        if let Some(interruption) = self.unwanted_interruption {
            scores.push(("unwanted_interruption", f64::from(interruption)));
        }
        if let Some(correct) = self.outcome_correct {
            scores.push(("outcome_correct", f64::from(correct)));
        }
        scores
    }
}

fn assess(
    case: &mut Case,
    decision: Decision,
    trace: &mut Trace,
) -> Result<Assessment, &'static str> {
    let (action, outcome) = match decision {
        Decision::Wait => (Action::Wait, None),
        Decision::Ask(_) => (Action::Ask, None),
        Decision::Offer(offer) => {
            if Some(offer.request()) != case.input.selected.as_ref() {
                return Err("offer targeted a different request");
            }
            let action = Action::Offer(offer.destination().into());
            let outcome = if case.action == action {
                Some(trace.accept(offer, &mut case.desk)?)
            } else {
                trace.dismiss();
                None
            };
            (action, outcome)
        }
    };
    Ok(Assessment {
        decision_correct: case.action == action,
        outcome_correct: case
            .outcome
            .zip(outcome)
            .map(|(expected, actual)| expected == actual),
        unwanted_interruption: (case.action == Action::Wait).then_some(action != Action::Wait),
        action,
        outcome,
    })
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn Error>> {
    let client = OpenAI::from_env()?;
    let model = model_name();
    let langfuse = Langfuse::from_env()?;
    let cases = cases();
    let total = cases.len();
    let mut results = Vec::new();
    let mut export_errors = 0;
    let mut latency_ms = 0.;
    for mut case in cases {
        let (decision, mut trace) = Trace::decide(&client, &model, &case.input).await;
        latency_ms += trace.latency_ms();
        let assessment = match decision {
            Ok(_) if !trace.model_called() => Err("fixture skipped the model"),
            Ok(d) => assess(&mut case, d, &mut trace),
            Err(DecisionError::Model(_)) => Err("model request failed"),
            Err(DecisionError::Json(_)) => Err("invalid model response"),
            Err(DecisionError::Incomplete) => Err("incomplete model response"),
        };
        let scores = assessment
            .as_ref()
            .map(Assessment::scores)
            .unwrap_or_else(|_| vec![("decision_correct", 0.)]);
        let exported = if let Some(lf) = &langfuse {
            Some(lf.export(&trace, Some(case.name), &scores).await)
        } else {
            None
        };
        let success = assessment.as_ref().is_ok_and(Assessment::passed);
        println!(
            "{}",
            json!({
                "case": case.name, "expected_action": case.action, "expected_outcome": case.outcome,
                "actual": assessment.as_ref().ok(), "model_called": trace.model_called(),
                "trace_id": trace.id(), "latency_ms": trace.latency_ms(), "passed": success,
                "exported": exported.as_ref().map(Result::is_ok)
            })
        );
        match assessment {
            Ok(result) => results.push(result),
            Err(error) => eprintln!("{}: {error}", case.name),
        }
        if let Some(Err(error)) = exported {
            export_errors += 1;
            eprintln!("{} export failed: {error}", case.name);
        }
    }
    let passed = results.iter().filter(|r| r.passed()).count();
    println!(
        "{}",
        json!({
            "model": model, "passed": passed, "total": total, "errors": total - results.len(),
            "decision_correct": results.iter().filter(|r| r.decision_correct).count(),
            "quiet_cases": results.iter().filter(|r| r.unwanted_interruption.is_some()).count(),
            "interruptions": results.iter().filter(|r| r.unwanted_interruption == Some(true)).count(),
            "accepted": results.iter().filter(|r| r.outcome.is_some()).count(),
            "verified": results.iter().filter(|r| r.outcome == Some(Outcome::Verified)).count(),
            "mean_latency_ms": latency_ms / total as f64, "export_errors": export_errors
        })
    );
    if passed != total || export_errors != 0 {
        return Err("evaluation failed".into());
    }
    Ok(())
}

#[cfg(test)]
#[path = "../../tests/support/mod.rs"]
pub mod support;

#[cfg(test)]
mod tests {
    use super::*;
    use rig_core::providers::openai::OpenAIConfig;
    use rig_http::test_utils::RecordingHttpClient;
    use serde_json::Value;

    async fn scripted(mut case: Case, choice: Value) -> Assessment {
        let reply = support::response(choice);
        let client = OpenAIConfig::new("test").connect(RecordingHttpClient::new(reply.to_string()));
        let (decision, mut trace) = Trace::decide(&client, "test", &case.input).await;
        assert!(trace.model_called(), "precheck skipped {}", case.name);
        assess(&mut case, decision.unwrap(), &mut trace).unwrap()
    }

    #[tokio::test]
    async fn changing_only_the_demonstrations_invalidates_a_fixed_choice() {
        let [first, reversed, ..] = cases();
        let mut input = first.input.clone();
        input
            .demonstrations
            .clone_from(&reversed.input.demonstrations);
        assert_eq!(json!(input), json!(reversed.input));
        let offer = json!({"kind":"offer","example_id":"P-103"});
        assert!(scripted(first, offer.clone()).await.passed());
        let wrong = scripted(reversed, offer).await;
        assert!(!wrong.passed());
        assert_eq!(wrong.outcome, None);
        assert_eq!(
            wrong.scores(),
            [("decision_correct", 0.), ("wrong_offer", 1.)]
        );
        assert_eq!(wrong.unwanted_interruption, None);
    }

    #[tokio::test]
    async fn every_fixture_reaches_the_model_and_scores_its_expected_result() {
        let offer = |id: &str| json!({"kind":"offer","example_id":id});
        let ask = json!({"kind":"ask","options":["New vendor","Renewal"],"question":"Is this a new vendor or a renewal?"});
        let wait = json!({"kind":"wait"});
        let replies = [
            offer("P-103"),
            offer("P-102"),
            offer("P-102"),
            ask,
            wait.clone(),
            wait,
            offer("P-103"),
            offer("P-103"),
        ];
        for (case, reply) in cases().into_iter().zip(replies) {
            let name = case.name;
            assert!(scripted(case, reply).await.passed(), "{name}");
        }
    }

    #[tokio::test]
    async fn clarification_also_interrupts_a_busy_user() {
        let [_, _, _, _, busy, ..] = cases();
        let ask =
            json!({"kind":"ask","options":["New vendor","Renewal"],"question":"Which category?"});
        let unexpected = scripted(busy, ask).await;
        assert!(!unexpected.passed());
        assert_eq!(
            unexpected.scores(),
            [("decision_correct", 0.), ("unwanted_interruption", 1.)]
        );
    }
}
