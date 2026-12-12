mod cases;
mod routine;

use carry_agent::{
    Decision, DecisionError, Langfuse, Matcher, OfferExit, Outcome, RoutineCase, RoutineKind,
    Trace, model_name, openai_client,
};
use cases::{Action, Case, cases};
use serde::Serialize;
use serde_json::json;
use std::{env, error::Error, fs};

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
}

fn assess(case: &mut Case, decision: Decision) -> Result<Assessment, &'static str> {
    let (action, outcome) = match decision {
        Decision::Wait => (Action::Wait, None),
        Decision::Ask(_) => (Action::Ask, None),
        Decision::Offer(offer) => {
            if Some(offer.request()) != case.input.selected.as_ref() {
                return Err("offer targeted a different request");
            }
            let action = Action::Offer(offer.destination().into());
            let outcome = if case.action == action {
                Some(offer.accept(&mut case.desk)?)
            } else {
                offer.end(OfferExit::Dismissed);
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

struct Evaluation {
    name: &'static str,
    action: Action,
    outcome: Option<Outcome>,
    kind: Option<RoutineKind>,
    trace: Trace,
    assessment: Result<Assessment, &'static str>,
}

impl Evaluation {
    fn scores(&self) -> Vec<(&'static str, f64)> {
        let correct = self.assessment.as_ref().is_ok_and(|a| a.decision_correct);
        let mut scores = vec![
            ("decision_correct", f64::from(correct)),
            ("model_called", f64::from(self.trace.model_called())),
            ("decision_ms", self.trace.decision_ms()),
        ];
        if let Some(kind) = self.kind {
            let name = match kind {
                RoutineKind::Cells => "decision_correct_cells",
                RoutineKind::Text => "decision_correct_text",
                RoutineKind::File => "decision_correct_file",
                RoutineKind::Compound => "decision_correct_compound",
            };
            scores.push((name, f64::from(correct)));
        }
        let Ok(actual) = &self.assessment else {
            return scores;
        };
        if matches!(actual.action, Action::Offer(_) | Action::Preview) {
            scores.push(("wrong_offer", f64::from(!correct)));
        }
        if let Some(interruption) = actual.unwanted_interruption {
            scores.push(("unwanted_interruption", f64::from(interruption)));
        }
        if let Some(correct) = actual.outcome_correct {
            scores.push(("outcome_correct", f64::from(correct)));
        }
        scores
    }
}

fn model_error(error: DecisionError) -> &'static str {
    match error {
        DecisionError::Model(_) => "model request failed",
        DecisionError::Json(_) => "invalid model response",
        DecisionError::Incomplete => "incomplete model response",
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn Error>> {
    let mut args = env::args_os().skip(1).peekable();
    let model = model_name();
    let Some(flag) = args.next() else {
        let client = openai_client()?;
        let runs = cases().into_iter().map(async |mut case| {
            let (decision, trace) = Trace::decide(&client, &model, &case.input).await;
            let assessment = match decision {
                Ok(_) if !trace.model_called() => Err("fixture skipped the model"),
                Ok(d) => assess(&mut case, d),
                Err(error) => Err(model_error(error)),
            };
            Evaluation {
                name: case.name,
                action: case.action,
                outcome: case.outcome,
                kind: None,
                trace,
                assessment,
            }
        });
        return evaluate(&model, runs).await;
    };
    const USAGE: &str = "Usage: carry-evaluate [--routine [--live [--identity KEY]...] FILE...]";
    let live = args.next_if(|arg| arg == "--live").is_some();
    let remaining = args.collect::<Vec<_>>();
    let mut files = remaining.as_slice();
    let mut identity = Vec::new();
    while let [option, key, rest @ ..] = files
        && live
        && option == "--identity"
    {
        let key = key.to_str().ok_or(USAGE)?;
        if key.starts_with("--") || key.trim().is_empty() {
            return Err(USAGE.into());
        }
        identity.push(key);
        files = rest;
    }
    if flag != "--routine"
        || files.is_empty()
        || files
            .iter()
            .any(|path| path.as_encoded_bytes().starts_with(b"--"))
    {
        return Err(USAGE.into());
    }
    let fixtures = files
        .iter()
        .enumerate()
        .map(|(i, path)| {
            let data =
                fs::read(path).map_err(|_| format!("cannot read routine fixture {}", i + 1))?;
            let case = RoutineCase::from_json(&data)
                .ok_or_else(|| format!("invalid routine fixture {}", i + 1))?;
            if !case.context.supports_identity(&identity) {
                return Err(format!("invalid identity for routine fixture {}", i + 1));
            }
            Ok(case)
        })
        .collect::<Result<Vec<_>, _>>()?;
    let client = live.then(openai_client).transpose()?;
    let matcher = match &client {
        Some(client) => Matcher::Description {
            client,
            model: &model,
            identity: &identity,
        },
        None => Matcher::Identity,
    };
    evaluate(
        if live { &model } else { "identity" },
        fixtures
            .into_iter()
            .map(|case| routine::replay(case, matcher)),
    )
    .await
}

async fn evaluate(
    model: &str,
    cases: impl ExactSizeIterator<Item = impl Future<Output = Evaluation>>,
) -> Result<(), Box<dyn Error>> {
    let langfuse = Langfuse::from_env()?;
    let total = cases.len();
    let mut quiet_cases = 0;
    let mut results = Vec::new();
    let mut export_errors = 0;
    let mut latencies = Vec::new();
    for (i, run) in cases.enumerate() {
        let case = run.await;
        quiet_cases += usize::from(case.action == Action::Wait);
        let latency_ms = case.trace.latency_ms();
        latencies.extend(latency_ms);
        let exported = if let Some(lf) = &langfuse {
            Some(
                lf.export(&case.trace, Some(case.name), &case.scores())
                    .await,
            )
        } else {
            None
        };
        let success = case.assessment.as_ref().is_ok_and(Assessment::passed);
        println!(
            "{}",
            json!({
                "ordinal": i + 1, "case": case.name, "expected_action": case.action, "expected_outcome": case.outcome,
                "target_kind": case.kind,
                "actual": case.assessment.as_ref().ok(), "model_called": case.trace.model_called(),
                "trace_id": case.trace.id(), "latency_ms": latency_ms, "passed": success,
                "decision_ms": case.trace.decision_ms(),
                "exported": exported.as_ref().map(Result::is_ok)
            })
        );
        match case.assessment {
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
