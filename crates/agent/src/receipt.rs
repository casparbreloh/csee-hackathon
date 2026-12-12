use crate::{Applied, Change, Outcome, Target};
use std::fmt::Display;

#[derive(Clone, Debug, PartialEq)]
pub struct Receipt {
    pub title: String,
    pub lines: Vec<String>,
    pub verified: bool,
}

fn guessed(change: &Change) -> bool {
    match &change.target {
        Target::Cells { values, .. } => values.iter().any(|cell| cell.guessed),
        Target::Text { fields } => fields.iter().any(|field| field.guessed),
        Target::File { .. } => false,
    }
}

fn line<E: Display>(change: &Change, applied: &Applied<E>) -> String {
    let mark = if guessed(change) { "? " } else { "" };
    let item = format!("{mark}{} · {}", change.app, change.summary);
    match applied {
        Applied::Outcome(Outcome::Verified) => format!("✓ {item}"),
        Applied::Outcome(Outcome::ContextChanged) => format!("✗ {item}: changed, nothing done"),
        Applied::Outcome(Outcome::Unverified) => format!("! {item}: not confirmed, check it"),
        Applied::Failed(error) => format!("✗ {item}: {error}"),
        Applied::Skipped => format!("– {item}: not attempted"),
    }
}

fn apps<'a, E>(
    results: &'a [(&'a Change, &'a Applied<E>)],
    keep: fn(&Applied<E>) -> bool,
) -> String {
    results
        .iter()
        .filter(|(_, applied)| keep(applied))
        .map(|(change, _)| change.app.as_str())
        .collect::<Vec<_>>()
        .join(" and ")
}

pub fn receipt<E: Display>(changes: &[Change], applied: &[Applied<E>]) -> Receipt {
    if changes.is_empty() || changes.len() != applied.len() {
        return Receipt {
            title: "Check the result in each app".to_owned(),
            lines: Vec::new(),
            verified: false,
        };
    }
    let results: Vec<_> = changes.iter().zip(applied).collect();
    let verified = results
        .iter()
        .all(|(_, result)| matches!(result, Applied::Outcome(Outcome::Verified)));
    let touched = results.iter().any(|(_, result)| {
        matches!(
            result,
            Applied::Outcome(Outcome::Verified | Outcome::Unverified) | Applied::Failed(_)
        )
    });
    let title = match (verified, results.as_slice()) {
        (true, [(change, _)]) => format!("Verified in {}", change.app),
        (true, [_, _]) => "Both changes verified".to_owned(),
        (true, all) => format!("All {} changes verified", all.len()),
        (false, _) if !touched => "Something changed. Nothing was done.".to_owned(),
        (false, _) => {
            let check = apps(&results, |result| {
                !matches!(
                    result,
                    Applied::Outcome(Outcome::Verified) | Applied::Skipped
                )
            });
            let held = apps(&results, |result| {
                matches!(result, Applied::Outcome(Outcome::Verified))
            });
            if held.is_empty() {
                format!("Check {check}")
            } else {
                format!("Check {check} · {held} verified")
            }
        }
    };
    Receipt {
        title,
        lines: results
            .iter()
            .map(|(change, result)| line(change, result))
            .collect(),
        verified,
    }
}
