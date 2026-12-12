use super::{MIN_EXAMPLES, agreed, position};
use crate::{
    Cell, Change, Target,
    decision::{same_identity, unique, visible},
    matching::valid,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TableCompletion {
    pub changes: Vec<Change>,
    pub runs: usize,
    pub evidence: Vec<TableEvidence>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TableEvidence {
    pub row: String,
    pub column: String,
    pub predictor: String,
    pub value: String,
    pub examples: Vec<String>,
}

fn literal(value: &str) -> bool {
    valid(value) && !value.starts_with(['=', '+', '-', '@'])
}

fn predict(
    header: &[String],
    prior: &[Vec<String>],
    current: &[String],
    target: usize,
) -> Option<(Cell, TableEvidence)> {
    if !current[target].is_empty() {
        return None;
    }
    let mut candidates = Vec::new();
    for (at, input) in current.iter().enumerate().skip(1) {
        if input.is_empty() {
            continue;
        }
        let matches = prior
            .iter()
            .filter(|row| !row[target].is_empty() && same_identity(&row[at], input))
            .collect::<Vec<_>>();
        if matches.len() < MIN_EXAMPLES {
            continue;
        }
        let output = agreed(matches.iter().map(|row| row[target].as_str()))?;
        if !literal(input) || !literal(output) {
            return None;
        }
        candidates.push((output, at, matches));
    }
    let output = agreed(candidates.iter().map(|(value, _, _)| *value))?;
    let (_, at, matches) = candidates
        .into_iter()
        .max_by_key(|(_, _, rows)| rows.len())?;
    Some((
        Cell {
            column: header[target].clone(),
            value: output.to_owned(),
            before: Some(current[target].clone()),
            guessed: false,
        },
        TableEvidence {
            row: current[0].clone(),
            column: header[target].clone(),
            predictor: header[at].clone(),
            value: current[at].clone(),
            examples: matches.iter().map(|row| row[0].clone()).collect(),
        },
    ))
}

pub fn complete_table(
    app: &str,
    table: &str,
    grid: &[Vec<String>],
    rows: &[String],
    columns: &[String],
) -> Option<TableCompletion> {
    let (header, data) = grid.split_first()?;
    if !visible(app)
        || !visible(table)
        || header.is_empty()
        || !unique(header.iter().map(|name| name.to_lowercase()))
        || data.iter().any(|row| row.len() != header.len())
        || !unique(
            data.iter()
                .filter(|row| row.iter().any(|cell| !cell.is_empty()))
                .map(|row| &row[0]),
        )
        || !unique(rows)
        || !unique(columns)
    {
        return None;
    }
    let targets = columns
        .iter()
        .map(|column| position(header, column).filter(|&at| at != 0))
        .collect::<Option<Vec<_>>>()?;
    let selected = rows
        .iter()
        .map(|key| data.iter().position(|row| &row[0] == key))
        .collect::<Option<Vec<_>>>()?;
    let prior = &data[..*selected.iter().min()?];
    let summary = format!("Fill {}", columns.join(", "));
    let mut changes = Vec::new();
    let mut evidence = Vec::new();
    for index in selected {
        let current = &data[index];
        let mut values = Vec::new();
        for &target in &targets {
            let (cell, proof) = predict(header, prior, current, target)?;
            values.push(cell);
            evidence.push(proof);
        }
        changes.push(Change {
            app: app.to_owned(),
            summary: summary.clone(),
            target: Target::Cells {
                table: table.to_owned(),
                row: current[0].clone(),
                values,
            },
        });
    }
    Some(TableCompletion {
        changes,
        runs: evidence.iter().map(|proof| proof.examples.len()).min()?,
        evidence,
    })
}
