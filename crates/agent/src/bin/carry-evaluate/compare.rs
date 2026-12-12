use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    error::Error,
    ffi::OsStr,
    fs::File,
    io::{BufRead, BufReader},
};

#[derive(Deserialize)]
struct Row {
    ordinal: usize,
    case: String,
    expected_action: Action,
    target_kind: Value,
    actual: Option<Actual>,
    decision_ms: f64,
}

#[derive(Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Action {
    Wait,
    Preview,
}

#[derive(Deserialize)]
struct Actual {
    action: Action,
    decision_correct: bool,
}

#[derive(Deserialize)]
struct Summary {
    model: String,
    total: usize,
}

#[derive(Serialize)]
struct Metrics {
    model: String,
    cases: usize,
    correct: usize,
    missed_offers: usize,
    unwanted_interruptions: usize,
    errors: usize,
    mean_decision_ms: f64,
}

impl Row {
    fn correct(&self) -> bool {
        self.actual
            .as_ref()
            .is_some_and(|actual| actual.decision_correct)
    }

    fn action(&self) -> Option<Action> {
        self.actual.as_ref().map(|actual| actual.action)
    }
}

fn read(path: &OsStr) -> Result<(Vec<Row>, Metrics), Box<dyn Error>> {
    let mut lines = BufReader::new(File::open(path)?)
        .lines()
        .collect::<Result<Vec<_>, _>>()?;
    let summary: Summary = serde_json::from_str(&lines.pop().ok_or("evaluation has no summary")?)?;
    let rows = lines
        .iter()
        .map(|line| serde_json::from_str::<Row>(line))
        .collect::<Result<Vec<_>, _>>()?;
    if rows.is_empty()
        || rows.len() != summary.total
        || rows
            .iter()
            .enumerate()
            .any(|(i, row)| row.ordinal != i + 1 || row.case != "routine" || row.decision_ms < 0.0)
    {
        return Err("expected a complete routine evaluation in fixture order".into());
    }
    let count = |predicate: fn(&Row) -> bool| rows.iter().filter(|row| predicate(row)).count();
    let metrics = Metrics {
        model: summary.model,
        cases: rows.len(),
        correct: count(Row::correct),
        missed_offers: count(|row| {
            row.expected_action == Action::Preview && row.action() == Some(Action::Wait)
        }),
        unwanted_interruptions: count(|row| {
            row.expected_action == Action::Wait && row.action() == Some(Action::Preview)
        }),
        errors: count(|row| row.actual.is_none()),
        mean_decision_ms: rows.iter().map(|row| row.decision_ms).sum::<f64>() / rows.len() as f64,
    };
    Ok((rows, metrics))
}

pub fn report(baseline: &OsStr, candidate: &OsStr) -> Result<Value, Box<dyn Error>> {
    let (before, baseline) = read(baseline)?;
    let (after, candidate) = read(candidate)?;
    if before.len() != after.len()
        || before
            .iter()
            .zip(&after)
            .any(|(a, b)| a.expected_action != b.expected_action || a.target_kind != b.target_kind)
    {
        return Err(
            "evaluation cases differ; run both builds on the same fixtures in the same order"
                .into(),
        );
    }
    let mut regressions = Vec::new();
    let mut improvements = Vec::new();
    for (a, b) in before.iter().zip(&after) {
        match (a.correct(), b.correct()) {
            (true, false) => regressions.push(a.ordinal),
            (false, true) => improvements.push(a.ordinal),
            _ => {}
        }
    }
    Ok(
        json!({"baseline": baseline, "candidate": candidate, "regressions": regressions, "improvements": improvements}),
    )
}
