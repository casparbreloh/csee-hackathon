use crate::{
    capture::{Change, Observation, TableSnapshot},
    changes::{Changes, Edit},
    event_workflow::{NamedSignal, SignalFrame, SignalValue},
};
use serde::Serialize;
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

#[derive(Clone, Debug)]
pub struct RecountPermit {
    continuity: Arc<AtomicU64>,
    generation: u64,
}

impl PartialEq for RecountPermit {
    fn eq(&self, other: &Self) -> bool {
        self.generation == other.generation && Arc::ptr_eq(&self.continuity, &other.continuity)
    }
}

impl Eq for RecountPermit {}

impl RecountPermit {
    pub fn current(&self) -> bool {
        self.continuity.load(Ordering::Acquire) == self.generation
    }
}

pub(crate) const START: &str = "inventory.count_started";
pub(crate) const COMMIT: &str = "inventory.recount_committed";
pub const INVENTORY_RECOUNT: &str = "inventory-recount";
pub const STOCK_TABLE: &str = "Stock count";

pub fn parse_recount_quantity(value: &str) -> Option<u64> {
    value
        .strip_suffix(",0")
        .or_else(|| value.strip_suffix(".0"))
        .unwrap_or(value)
        .parse()
        .ok()
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize)]
pub struct RecountEvidence {
    pub document: String,
    pub row_key: String,
    pub expected: String,
    pub recount: String,
    pub reason: String,
    pub commit_events: [String; 2],
}

#[derive(Clone, PartialEq, Eq)]
struct Row {
    document: String,
    key: String,
}

impl Row {
    fn binding(&self) -> String {
        format!("{}\u{1f}{}", self.document, self.key)
    }
}

struct CommittedCount {
    row: Row,
    event_id: String,
    value: String,
}

pub(crate) struct RecountSignals {
    changes: Changes,
    opened: Option<CommittedCount>,
    continuity: Arc<AtomicU64>,
}

impl RecountSignals {
    pub fn new() -> Self {
        Self {
            changes: Changes::new(super::recount_capture()),
            opened: None,
            continuity: Arc::default(),
        }
    }

    pub fn interrupt(&mut self) {
        self.changes = Changes::new(super::recount_capture());
        self.invalidate();
    }

    pub fn invalidate(&mut self) {
        self.opened = None;
        self.continuity.fetch_add(1, Ordering::AcqRel);
    }

    pub fn permit(&self) -> RecountPermit {
        RecountPermit {
            continuity: self.continuity.clone(),
            generation: self.continuity.load(Ordering::Acquire),
        }
    }

    pub fn extract(
        &mut self,
        event: &Observation,
        frame: &mut SignalFrame,
    ) -> Option<RecountEvidence> {
        let changes = self.changes.observe(event);
        let Change::TableRead { app, table, .. } = &event.change else {
            if matches!(
                event.change,
                Change::AppActivated { .. }
                    | Change::AccessibilityPermission { .. }
                    | Change::AccessibilityUnavailable { .. }
            ) {
                self.opened = None;
            }
            return None;
        };
        if app.bundle_id.as_deref() != Some("com.apple.Numbers") {
            return None;
        }
        let selected = table
            .selection
            .filter(|selected| selected.rows == 1)
            .and_then(|selected| table.rows.get(selected.row))
            .and_then(|row| row.first());
        if self.opened.as_ref().is_some_and(|open| {
            open.row.document != table.document
                || table.table != STOCK_TABLE
                || selected != Some(&open.row.key)
        }) {
            self.opened = None;
        }
        let [edit] = changes.as_slice() else {
            if !changes.is_empty() {
                self.opened = None;
            }
            return None;
        };
        let Edit::Cell {
            document,
            table: name,
            row_key,
            column,
            after,
            ..
        } = &edit.change
        else {
            return None;
        };
        if document != &table.document || name != STOCK_TABLE || table.table != STOCK_TABLE {
            self.opened = None;
            return None;
        }
        let (row, values) = row_by_key(table, row_key)?;
        let mut signal = |name: &str| {
            frame.signals.push(NamedSignal {
                name: name.into(),
                value: Some(SignalValue::Text(row.binding())),
                source_app: app.clone(),
                observation_id: event.event_id.clone(),
                observed_at_ms: event.observed_at_ms,
            })
        };
        let read = |name| cell(&table.rows[0], values, name);
        match column.as_str() {
            "Count 1" => {
                self.opened = None;
                if parse_recount_quantity(after).is_some() {
                    signal(START);
                }
            }
            "Recount" if selected == Some(row_key) => {
                self.opened = Some(CommittedCount {
                    row: row.clone(),
                    event_id: event.event_id.clone(),
                    value: after.clone(),
                });
            }
            "Reason" if selected == Some(row_key) => {
                let opened = self.opened.take()?;
                if after.trim().is_empty() || read("Recount")? != opened.value {
                    return None;
                }
                let evidence = RecountEvidence {
                    document: row.document.clone(),
                    row_key: row.key.clone(),
                    expected: read("Expected")?.into(),
                    recount: read("Recount")?.into(),
                    reason: read("Reason")?.into(),
                    commit_events: [opened.event_id, event.event_id.clone()],
                };
                signal(COMMIT);
                return Some(evidence);
            }
            _ => self.opened = None,
        }
        None
    }
}

fn row_by_key<'a>(table: &'a TableSnapshot, key: &String) -> Option<(Row, &'a [String])> {
    if table.table != STOCK_TABLE || table.header_rows != 1 || table.document.is_empty() {
        return None;
    }
    let (header, rows) = table.rows.split_first()?;
    let mut matching = rows.iter().filter(|row| row.first() == Some(key));
    let (Some(values), None) = (matching.next(), matching.next()) else {
        return None;
    };
    if header.first()?.as_str() != "Item key" {
        return None;
    }
    let (sku, bin) = (cell(header, values, "SKU")?, cell(header, values, "Bin")?);
    if sku.len() != 4
        || !sku.bytes().all(|byte| byte.is_ascii_digit())
        || bin.is_empty()
        || *key != format!("{sku} / {bin}")
    {
        return None;
    }
    Some((
        Row {
            document: table.document.clone(),
            key: key.clone(),
        },
        values,
    ))
}

fn cell<'a>(header: &[String], row: &'a [String], name: &str) -> Option<&'a str> {
    let mut matching = header
        .iter()
        .enumerate()
        .filter(|(_, header)| *header == name);
    let ((index, _), None) = (matching.next()?, matching.next()) else {
        return None;
    };
    row.get(index).map(String::as_str)
}
