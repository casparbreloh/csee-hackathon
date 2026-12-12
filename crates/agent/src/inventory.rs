use carry_observation::live_source::{RecountEvidence, STOCK_TABLE, parse_recount_quantity};

use crate::{
    Change, Target,
    live::{Desk, position},
    plan::Cell,
};

pub(crate) const APP: &str = "Numbers";

pub(crate) fn discrepancy(evidence: &RecountEvidence) -> Option<String> {
    if evidence.reason.trim().is_empty() {
        return None;
    }
    let (expected, recount) = (
        parse_recount_quantity(&evidence.expected)?,
        parse_recount_quantity(&evidence.recount)?,
    );
    use std::cmp::Ordering::*;
    match recount.cmp(&expected) {
        Less => Some(format!("{} short", expected - recount)),
        Greater => Some(format!("{} over", recount - expected)),
        Equal => None,
    }
}

pub(crate) fn change(evidence: &RecountEvidence, desk: &mut impl Desk) -> Option<Change> {
    let discrepancy = discrepancy(evidence)?;
    let grid = desk.recount_table(&evidence.document, STOCK_TABLE, &evidence.row_key)?;
    let (header, rows) = grid.split_first()?;
    let mut found = rows
        .iter()
        .filter(|row| row.first() == Some(&evidence.row_key));
    let (Some(row), None) = (found.next(), found.next()) else {
        return None;
    };
    let read = |name| row.get(position(header, name)?).map(String::as_str);
    if header.first()?.as_str() != "Item key"
        || evidence.row_key != format!("{} / {}", read("SKU")?, read("Bin")?)
        || read("Expected")? != evidence.expected
        || read("Recount")? != evidence.recount
        || read("Reason")? != evidence.reason
        || !read("Review")?.is_empty()
        || !read("Discrepancy")?.is_empty()
    {
        return None;
    }
    let values = [
        ("Review", "Pending supervisor review".into()),
        ("Discrepancy", discrepancy),
    ]
    .into_iter()
    .map(|(column, value)| Cell {
        column: column.into(),
        value,
        before: Some(String::new()),
        guessed: false,
    })
    .collect();
    Some(Change {
        app: APP.into(),
        summary: format!("Flag {} for supervisor review", evidence.row_key),
        target: Target::Cells {
            table: STOCK_TABLE.into(),
            row: evidence.row_key.clone(),
            values,
        },
    })
}
