use crate::{
    Cell, Change, Field, Target,
    decision::{same_identity, visible},
    live::{Desk, position},
    text::same_label,
};
use carry_observation::changes::Spot;
use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    path::{Path, PathBuf},
};

const VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct When {
    pub column: String,
    pub value: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Rule {
    Cells {
        app: String,
        table: String,
        when: When,
        column: String,
        value: String,
    },
    Never {
        app: String,
        table: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        when: Option<When>,
        column: String,
        value: String,
    },
    Form {
        app: String,
        label: String,
        value: String,
    },
    File {
        app: String,
        from: String,
        to: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    Correct,
    Explicit,
    Learned,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Remembered {
    pub rule: Rule,
    pub source: Origin,
    pub created_ms: u64,
    pub uses: u64,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Stored {
    version: u32,
    rules: Vec<Remembered>,
}

#[derive(Debug, Default)]
pub struct Memory {
    path: Option<PathBuf>,
    rules: Vec<Remembered>,
    error: Option<io::Error>,
}

pub(crate) enum Recalled {
    Changes(Vec<Change>, Vec<Rule>),
    Quiet,
    Unmatched(Rule),
    Nothing,
}

fn same(left: &str, right: &str) -> bool {
    same_identity(left.trim(), right.trim())
}

fn blank(text: &str) -> bool {
    text.trim().is_empty()
}

fn named(text: &str) -> bool {
    visible(text) && text.trim() == text
}

impl When {
    fn holds(&self, header: &[String], row: &[String]) -> bool {
        position(header, &self.column)
            .and_then(|at| row.get(at))
            .is_some_and(|cell| same(cell, &self.value))
    }
}

impl Rule {
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Cells { .. } => "cells",
            Self::Never { .. } => "never",
            Self::Form { .. } => "form",
            Self::File { .. } => "file",
        }
    }

    pub fn app(&self) -> &str {
        match self {
            Self::Cells { app, .. }
            | Self::Never { app, .. }
            | Self::Form { app, .. }
            | Self::File { app, .. } => app,
        }
    }

    pub fn describe(&self) -> String {
        match self {
            Self::Cells {
                when,
                column,
                value,
                ..
            } => format!("{} {} → {column} {value}", when.column, when.value),
            Self::Never {
                when,
                column,
                value,
                ..
            } => match when {
                Some(when) => format!("Never {column} {value} for {} {}", when.column, when.value),
                None => format!("Never {column} {value}"),
            },
            Self::Form {
                app, label, value, ..
            } => format!("{label} → {value} in {app}"),
            Self::File { from, to, .. } => format!("Files in {from} → {to}"),
        }
    }

    fn valid(&self) -> bool {
        match self {
            Self::Cells {
                app,
                table,
                when,
                column,
                value,
            } => {
                [app, table, column, value, &when.column, &when.value]
                    .into_iter()
                    .all(|text| named(text))
                    && when.column != *column
            }
            Self::Never {
                app,
                table,
                when,
                column,
                value,
            } => {
                [app, table, column, value].into_iter().all(|t| named(t))
                    && when.as_ref().is_none_or(|when| {
                        named(&when.column) && named(&when.value) && when.column != *column
                    })
            }
            Self::Form { app, label, value } => [app, label, value].into_iter().all(|t| named(t)),
            Self::File { app, from, to } => named(app) && from != to && named(to),
        }
    }

    fn supersedes(&self, other: &Rule) -> bool {
        match (self, other) {
            (
                Self::Cells {
                    app,
                    table,
                    when,
                    column,
                    ..
                },
                Self::Cells {
                    app: a,
                    table: t,
                    when: w,
                    column: c,
                    ..
                },
            ) => {
                app == a
                    && table == t
                    && column == c
                    && when.column == w.column
                    && same(&when.value, &w.value)
            }
            (
                Self::Cells {
                    app,
                    table,
                    when,
                    column,
                    value,
                },
                Self::Never {
                    app: a,
                    table: t,
                    when: w,
                    column: c,
                    value: v,
                },
            )
            | (
                Self::Never {
                    app: a,
                    table: t,
                    when: w,
                    column: c,
                    value: v,
                },
                Self::Cells {
                    app,
                    table,
                    when,
                    column,
                    value,
                },
            ) => {
                app == a
                    && table == t
                    && column == c
                    && same(value, v)
                    && w.as_ref()
                        .is_none_or(|w| w.column == when.column && same(&w.value, &when.value))
            }
            (
                Self::Form { app, label, .. },
                Self::Form {
                    app: a, label: l, ..
                },
            ) => app == a && same_label(label, l),
            (
                Self::File { app, from, .. },
                Self::File {
                    app: a, from: f, ..
                },
            ) => app == a && from == f,
            _ => false,
        }
    }

    fn table_of(&self, of_app: &str, of_table: &str) -> bool {
        match self {
            Self::Cells { app, table, .. } | Self::Never { app, table, .. } => {
                app == of_app && table == of_table
            }
            _ => false,
        }
    }
}

impl Memory {
    pub fn open(path: impl AsRef<Path>) -> io::Result<Self> {
        let path = path.as_ref().to_path_buf();
        let rules = match fs::read(&path) {
            Ok(bytes) => {
                let stored: Stored = serde_json::from_slice(&bytes)
                    .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
                if stored.version != VERSION {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "unsupported memory version",
                    ));
                }
                stored.rules
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => Vec::new(),
            Err(error) => return Err(error),
        };
        Ok(Self {
            path: Some(path),
            rules,
            error: None,
        })
    }

    pub fn rules(&self) -> &[Remembered] {
        &self.rules
    }

    pub fn is_empty(&self) -> bool {
        self.rules.is_empty()
    }

    pub fn remember(&mut self, rule: Rule, source: Origin, at_ms: u64) -> io::Result<bool> {
        if !rule.valid() || self.rules.iter().any(|kept| kept.rule == rule) {
            return Ok(false);
        }
        self.rules.retain(|kept| !rule.supersedes(&kept.rule));
        self.rules.push(Remembered {
            rule,
            source,
            created_ms: at_ms,
            uses: 0,
        });
        self.save()?;
        Ok(true)
    }

    pub fn forget(&mut self, index: usize) -> io::Result<bool> {
        if index >= self.rules.len() {
            return Ok(false);
        }
        self.rules.remove(index);
        self.save()?;
        Ok(true)
    }

    pub fn forget_all(&mut self) -> io::Result<()> {
        self.rules.clear();
        self.save()
    }

    pub fn take_error(&mut self) -> Option<io::Error> {
        self.error.take()
    }

    pub(crate) fn keep(&mut self, rule: Rule, source: Origin, at_ms: u64) {
        if let Err(error) = self.remember(rule, source, at_ms) {
            self.error = Some(error);
        }
    }

    pub(crate) fn used(&mut self, rules: &[Rule]) {
        let mut counted = false;
        for kept in self
            .rules
            .iter_mut()
            .filter(|kept| rules.contains(&kept.rule))
        {
            kept.uses += 1;
            counted = true;
        }
        if counted && let Err(error) = self.save() {
            self.error = Some(error);
        }
    }

    fn save(&self) -> io::Result<()> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let bytes = serde_json::to_vec_pretty(&Stored {
            version: VERSION,
            rules: self.rules.clone(),
        })
        .map_err(io::Error::other)?;
        let staged = path.with_extension("json.tmp");
        fs::write(&staged, bytes)?;
        fs::rename(&staged, path)
    }

    pub(crate) fn covers(&self, app: &str, at: &Spot) -> bool {
        self.rules.iter().any(|kept| match (&kept.rule, at) {
            (
                Rule::Cells {
                    app: a, table: t, ..
                },
                Spot::Row { table, .. },
            ) => a == app && t == table,
            (Rule::Form { app: a, .. }, Spot::Field { .. }) => a == app,
            (Rule::File { app: a, from, .. }, Spot::File { folder, .. }) => {
                a == app && from == folder
            }
            _ => false,
        })
    }

    pub(crate) fn forms(&self, app: &str) -> bool {
        self.rules
            .iter()
            .any(|kept| matches!(&kept.rule, Rule::Form { app: a, .. } if a == app))
    }

    pub(crate) fn recall<D: Desk>(
        &self,
        app: &str,
        at: &Spot,
        examples: &[&str],
        desk: &mut D,
    ) -> Recalled {
        if !self.covers(app, at) {
            return Recalled::Nothing;
        }
        match at {
            Spot::Row { table, row_key, .. } => match desk.table(app, table) {
                Ok(grid) => self.row(app, table, &grid, row_key, examples),
                Err(_) => Recalled::Quiet,
            },
            Spot::File { folder, name } => self.file(app, folder, name, desk),
            Spot::Field { .. } => self.form(app, desk),
        }
    }

    fn row(
        &self,
        app: &str,
        table: &str,
        grid: &[Vec<String>],
        key: &str,
        examples: &[&str],
    ) -> Recalled {
        let Some((header, rows)) = grid.split_first() else {
            return Recalled::Quiet;
        };
        let mut keyed = rows
            .iter()
            .filter(|cells| cells.first().map(String::as_str) == Some(key));
        let (Some(row), None) = (keyed.next(), keyed.next()) else {
            return Recalled::Quiet;
        };
        let applicable: Vec<(&When, &String, &String, &Rule)> = self
            .rules
            .iter()
            .filter_map(|kept| match &kept.rule {
                Rule::Cells {
                    app: a,
                    table: t,
                    when,
                    column,
                    value,
                } if a == app && t == table && when.holds(header, row) => {
                    Some((when, column, value, &kept.rule))
                }
                _ => None,
            })
            .collect();
        if applicable.is_empty() {
            return self.unmatched(app, table, header, rows, row, examples);
        }
        let mut values = Vec::new();
        let mut used = Vec::new();
        for (when, column, value, rule) in &applicable {
            if applicable
                .iter()
                .any(|(_, other, wanted, _)| other == column && !same(wanted, value))
            {
                return Recalled::Quiet;
            }
            let Some(at) = position(header, column).filter(|at| *at > 0) else {
                return Recalled::Quiet;
            };
            if self.forbids(app, table, header, row, column, value) {
                return Recalled::Quiet;
            }
            let peers_disagree = rows.iter().any(|other| {
                other.first().map(String::as_str) != Some(key)
                    && when.holds(header, other)
                    && other
                        .get(at)
                        .is_some_and(|cell| !blank(cell) && !same(cell, value))
            });
            if peers_disagree {
                return Recalled::Quiet;
            }
            let current = row.get(at).cloned().unwrap_or_default();
            if same(&current, value) {
                continue;
            }
            if !blank(&current) {
                return Recalled::Quiet;
            }
            if values
                .iter()
                .any(|cell: &Cell| cell.column == header[at].trim())
            {
                continue;
            }
            values.push(Cell {
                column: header[at].trim().to_owned(),
                value: (*value).clone(),
                before: Some(current),
                guessed: false,
            });
            used.push((*rule).clone());
        }
        if values.is_empty() {
            return Recalled::Quiet;
        }
        let summary = format!(
            "Set {}",
            values
                .iter()
                .map(|cell| cell.column.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        );
        Recalled::Changes(
            vec![Change {
                app: app.to_owned(),
                summary,
                target: Target::Cells {
                    table: table.to_owned(),
                    row: key.to_owned(),
                    values,
                },
            }],
            used,
        )
    }

    fn forbids(
        &self,
        app: &str,
        table: &str,
        header: &[String],
        row: &[String],
        column: &str,
        value: &str,
    ) -> bool {
        self.rules.iter().any(|kept| match &kept.rule {
            Rule::Never {
                app: a,
                table: t,
                when,
                column: c,
                value: v,
            } => {
                a == app
                    && t == table
                    && c.trim() == column.trim()
                    && same(v, value)
                    && when.as_ref().is_none_or(|when| when.holds(header, row))
            }
            _ => false,
        })
    }

    fn file<D: Desk>(&self, app: &str, folder: &str, name: &str, desk: &mut D) -> Recalled {
        let Some((rule, to)) = self.rules.iter().find_map(|kept| match &kept.rule {
            Rule::File { app: a, from, to } if a == app && from == folder => Some((&kept.rule, to)),
            _ => None,
        }) else {
            return Recalled::Nothing;
        };
        let here = desk.folder(app, folder).ok();
        if !here.is_some_and(|names| names.iter().any(|n| n == name))
            || to == folder
            || desk.folder(app, to).is_err()
        {
            return Recalled::Quiet;
        }
        Recalled::Changes(
            vec![Change {
                app: app.to_owned(),
                summary: format!("Move {name} to {to}"),
                target: Target::File {
                    name: name.to_owned(),
                    from: folder.to_owned(),
                    to: to.clone(),
                },
            }],
            vec![rule.clone()],
        )
    }

    fn form<D: Desk>(&self, app: &str, desk: &mut D) -> Recalled {
        let Ok(slots) = desk.fields(app) else {
            return Recalled::Quiet;
        };
        let mut fields = Vec::new();
        let mut used = Vec::new();
        let mut matched = false;
        for kept in &self.rules {
            let Rule::Form {
                app: a,
                label,
                value,
            } = &kept.rule
            else {
                continue;
            };
            if a != app {
                continue;
            }
            let mut found = slots.iter().filter(|slot| same_label(&slot.label, label));
            let (Some(slot), None) = (found.next(), found.next()) else {
                continue;
            };
            if slot.secure {
                return Recalled::Quiet;
            }
            matched = true;
            if same(&slot.value, value) {
                continue;
            }
            if !blank(&slot.value) {
                return Recalled::Quiet;
            }
            fields.push(Field {
                label: slot.label.clone(),
                value: value.clone(),
                before: Some(slot.value.clone()),
                guessed: false,
            });
            used.push(kept.rule.clone());
        }
        if fields.is_empty() {
            return if matched {
                Recalled::Quiet
            } else {
                Recalled::Nothing
            };
        }
        Recalled::Changes(
            vec![Change {
                app: app.to_owned(),
                summary: "Fill".to_owned(),
                target: Target::Text { fields },
            }],
            used,
        )
    }

    fn unmatched(
        &self,
        app: &str,
        table: &str,
        header: &[String],
        rows: &[Vec<String>],
        row: &[String],
        examples: &[&str],
    ) -> Recalled {
        let fact = |cells: &[String], column: &str| {
            position(header, column)
                .and_then(|at| cells.get(at))
                .map(|cell| cell.trim().to_owned())
        };
        self.rules
            .iter()
            .find(|kept| match &kept.rule {
                Rule::Cells {
                    app: a,
                    table: t,
                    when,
                    ..
                } if a == app && t == table => {
                    let here = fact(row, &when.column);
                    examples.iter().any(|item| {
                        rows.iter()
                            .find(|cells| cells.first().map(String::as_str) == Some(*item))
                            .is_none_or(|other| {
                                fact(other, &when.column).is_none_or(|there| {
                                    here.as_deref().is_none_or(|here| !same(&there, here))
                                })
                            })
                    })
                }
                _ => false,
            })
            .map_or(Recalled::Nothing, |kept| {
                Recalled::Unmatched(kept.rule.clone())
            })
    }

    pub(crate) fn reads(&self, change: &Change) -> Option<(String, String)> {
        match &change.target {
            Target::Cells { table, .. }
                if self
                    .rules
                    .iter()
                    .any(|kept| kept.rule.table_of(&change.app, table)) =>
            {
                Some((change.app.clone(), table.clone()))
            }
            _ => None,
        }
    }

    pub(crate) fn objects(&self, change: &Change, grid: Option<&[Vec<String>]>) -> bool {
        match &change.target {
            Target::Cells { table, row, values } => {
                let Some((header, rows)) = grid.and_then(|grid| grid.split_first()) else {
                    return self.reads(change).is_some();
                };
                let Some(cells) = rows
                    .iter()
                    .find(|cells| cells.first().map(String::as_str) == Some(row.as_str()))
                else {
                    return true;
                };
                values.iter().any(|cell| {
                    self.forbids(&change.app, table, header, cells, &cell.column, &cell.value)
                        || self.rules.iter().any(|kept| match &kept.rule {
                            Rule::Cells {
                                app,
                                table: t,
                                when,
                                column,
                                value,
                            } => {
                                *app == change.app
                                    && t == table
                                    && column.trim() == cell.column.trim()
                                    && when.holds(header, cells)
                                    && !same(value, &cell.value)
                            }
                            _ => false,
                        })
                })
            }
            Target::Text { fields } => fields.iter().any(|field| {
                self.rules.iter().any(|kept| match &kept.rule {
                    Rule::Form { app, label, value } => {
                        *app == change.app
                            && same_label(label, &field.label)
                            && !same(value, &field.value)
                    }
                    _ => false,
                })
            }),
            Target::File { from, to, .. } => self.rules.iter().any(|kept| match &kept.rule {
                Rule::File {
                    app,
                    from: f,
                    to: t,
                } => *app == change.app && f == from && t != to,
                _ => false,
            }),
        }
    }
}

pub(crate) fn generalise(
    grid: &[Vec<String>],
    app: &str,
    table: &str,
    key: &str,
    column: &str,
    value: &str,
) -> Option<Rule> {
    let (header, rows) = grid.split_first()?;
    let target = position(header, column).filter(|at| *at > 0)?;
    let mut keyed = rows
        .iter()
        .filter(|cells| cells.first().map(String::as_str) == Some(key));
    let (Some(row), None) = (keyed.next(), keyed.next()) else {
        return None;
    };
    let mut candidates = Vec::new();
    for (at, name) in header.iter().enumerate().skip(1) {
        if at == target || blank(name) || position(header, name) != Some(at) {
            continue;
        }
        let Some(fact) = row.get(at).filter(|fact| !blank(fact)) else {
            continue;
        };
        let peers: Vec<&Vec<String>> = rows
            .iter()
            .filter(|other| {
                other.first().map(String::as_str) != Some(key)
                    && other.get(at).is_some_and(|cell| same(cell, fact))
            })
            .collect();
        if peers.is_empty() {
            continue;
        }
        let filled: Vec<&String> = peers
            .iter()
            .filter_map(|other| other.get(target).filter(|cell| !blank(cell)))
            .collect();
        if filled.iter().any(|cell| !same(cell, value)) {
            continue;
        }
        candidates.push((at, fact, filled.len()));
    }
    let supported: Vec<_> = candidates.iter().filter(|(_, _, n)| *n > 0).collect();
    let (at, fact, _) = match (&supported[..], &candidates[..]) {
        ([only], _) => **only,
        ([], [only]) => *only,
        _ => return None,
    };
    let rule = Rule::Cells {
        app: app.to_owned(),
        table: table.to_owned(),
        when: When {
            column: header[at].trim().to_owned(),
            value: fact.trim().to_owned(),
        },
        column: header[target].trim().to_owned(),
        value: value.trim().to_owned(),
    };
    rule.valid().then_some(rule)
}

pub(crate) fn learned(change: &Change, grid: Option<&[Vec<String>]>) -> Vec<Rule> {
    match &change.target {
        Target::Cells { table, row, values } => grid
            .map(|grid| {
                values
                    .iter()
                    .filter_map(|cell| {
                        generalise(grid, &change.app, table, row, &cell.column, &cell.value)
                    })
                    .collect()
            })
            .unwrap_or_default(),
        Target::Text { fields } => fields
            .iter()
            .map(|field| Rule::Form {
                app: change.app.clone(),
                label: field.label.trim().to_owned(),
                value: field.value.clone(),
            })
            .filter(Rule::valid)
            .collect(),
        Target::File { from, to, .. } => {
            let rule = Rule::File {
                app: change.app.clone(),
                from: from.clone(),
                to: to.clone(),
            };
            if rule.valid() { vec![rule] } else { Vec::new() }
        }
    }
}
