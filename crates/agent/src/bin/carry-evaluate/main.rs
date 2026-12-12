mod cases;

use carry_agent::{
    Decision, DecisionError, Langfuse, OfferExit, Outcome, Trace, model_name, openai_client,
};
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
                trace.end_offer(OfferExit::Dismissed);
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
    let client = openai_client()?;
    let model = model_name();
    let langfuse = Langfuse::from_env()?;
    let cases = cases();
    let total = cases.len();
    let quiet_cases = cases
        .iter()
        .filter(|case| case.action == Action::Wait)
        .count();
    let mut results = Vec::new();
    let mut export_errors = 0;
    let mut latencies = Vec::new();
    for mut case in cases {
        let (decision, mut trace) = Trace::decide(&client, &model, &case.input).await;
        let latency_ms = trace.latency_ms();
        latencies.extend(latency_ms);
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
                "trace_id": trace.id(), "latency_ms": latency_ms, "passed": success,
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
    let mean_latency_ms =
        (!latencies.is_empty()).then(|| latencies.iter().sum::<f64>() / latencies.len() as f64);
    println!(
        "{}",
        json!({
            "model": model, "passed": passed, "total": total, "errors": total - results.len(),
            "decision_correct": results.iter().filter(|r| r.decision_correct).count(),
            "quiet_cases": quiet_cases,
            "interruptions": results.iter().filter(|r| r.unwanted_interruption == Some(true)).count(),
            "accepted": results.iter().filter(|r| r.outcome.is_some()).count(),
            "verified": results.iter().filter(|r| r.outcome == Some(Outcome::Verified)).count(),
            "latency_samples": latencies.len(), "mean_latency_ms": mean_latency_ms,
            "export_errors": export_errors
        })
    );
    if passed != total || export_errors != 0 {
        return Err("evaluation failed".into());
    }
    Ok(())
}
