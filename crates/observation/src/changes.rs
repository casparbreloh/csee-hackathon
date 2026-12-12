use std::{
    collections::HashSet,
    path::{Component, Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use crate::capture::{AppIdentity, Change, Field, Observation, TableSnapshot};

pub const DENIED_APPS: &[&str] = &[
    "com.1password.1password",
    "com.agilebits.onepassword7",
    "com.agilebits.onepassword-osx",
    "com.bitwarden.desktop",
    "com.lastpass.LastPass",
    "com.dashlane.dashlanephonefinal",
    "org.keepassxc.keepassxc",
    "com.apple.Passwords",
    "com.apple.keychainaccess",
    "com.apple.Terminal",
    "com.googlecode.iterm2",
    "dev.warp.Warp-Stable",
    "com.mitchellh.ghostty",
    "net.kovidgoyal.kitty",
    "io.alacritty",
    "com.github.wez.wezterm",
    "com.apple.systempreferences",
    "com.apple.Settings",
    "com.apple.SecurityAgent",
    "com.apple.loginwindow",
];

pub const NUMBERS_APPS: &[&str] = &["com.apple.Numbers", "com.apple.iWork.Numbers"];

const TEMPORARY_SUFFIXES: &[&str] = &[
    ".tmp",
    ".temp",
    ".part",
    ".partial",
    ".crdownload",
    ".download",
    ".swp",
    ".swx",
    "~",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChangeConfig {
    file_root: Option<PathBuf>,
    denied: Vec<String>,
    numbers_document_ids: bool,
    numbers_table_only: Option<&'static str>,
}

impl Default for ChangeConfig {
    fn default() -> Self {
        Self::new()
    }
}

impl ChangeConfig {
    pub fn new() -> Self {
        Self {
            file_root: std::env::var_os("HOME").map(PathBuf::from),
            denied: DENIED_APPS.iter().map(|&id| id.to_owned()).collect(),
            numbers_document_ids: false,
            numbers_table_only: None,
        }
    }

    pub fn with_file_root(mut self, root: impl Into<PathBuf>) -> Self {
        self.file_root = Some(root.into());
        self
    }

    pub fn without_file_root(mut self) -> Self {
        self.file_root = None;
        self
    }

    pub fn deny(mut self, bundle_id: impl Into<String>) -> Self {
        self.denied.push(bundle_id.into());
        self
    }

    pub(crate) fn with_numbers_document_ids(mut self) -> Self {
        self.numbers_document_ids = true;
        self
    }

    pub(crate) fn for_numbers_table(mut self, table: &'static str) -> Self {
        self.numbers_table_only = Some(table);
        self.file_root = None;
        self
    }

    pub fn file_root(&self) -> Option<&Path> {
        self.file_root.as_deref()
    }

    pub fn denies(&self, app: &AppIdentity) -> bool {
        self.denies_bundle(app.bundle_id.as_deref())
    }

    pub fn denies_bundle(&self, bundle_id: Option<&str>) -> bool {
        bundle_id.is_none_or(|id| self.denied.iter().any(|denied| denied == id))
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn native_json(&self) -> String {
        serde_json::json!({
            "denied_bundle_ids": self.denied,
            "numbers_bundle_ids": NUMBERS_APPS,
            "numbers_document_ids": self.numbers_document_ids,
            "numbers_table_only": self.numbers_table_only,
            "file_root": self.file_root,
        })
        .to_string()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChangeApp {
    pub bundle_id: Option<String>,
    pub name: String,
}

impl From<&AppIdentity> for ChangeApp {
    fn from(app: &AppIdentity) -> Self {
        Self {
            bundle_id: app.bundle_id.clone(),
            name: app.name.clone(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Edit {
    Cell {
        document: String,
        table: String,
        row_key: String,
        column: String,
        before: String,
        after: String,
    },
    Field {
        label: Option<String>,
        role: Option<String>,
        before: String,
        after: String,
    },
    FileMove {
        name: String,
        from_folder: String,
        to_folder: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChangeEvent {
    pub session_id: String,
    pub sequence: u64,
    pub at_ms: u64,
    pub app: ChangeApp,
    pub window: Option<String>,
    pub change: Edit,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Spot {
    Row {
        document: String,
        table: String,
        row_key: String,
    },
    Field {
        label: String,
    },
    File {
        folder: String,
        name: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Presence {
    pub session_id: String,
    pub at_ms: u64,
    pub app: ChangeApp,
    pub window: Option<String>,
    pub at: Spot,
}

pub struct Presences {
    config: ChangeConfig,
    session_id: String,
    granted: bool,
    foreground: Option<AppIdentity>,
    last: Option<(Option<String>, Spot)>,
}

impl Presences {
    pub fn new(config: ChangeConfig) -> Self {
        Self {
            config,
            session_id: String::new(),
            granted: false,
            foreground: None,
            last: None,
        }
    }

    pub fn interrupt(&mut self) {
        self.last = None;
    }

    pub fn observe(&mut self, event: &Observation) -> Option<Presence> {
        if event.schema_version != 1 {
            return None;
        }
        if self.session_id != event.session_id {
            self.session_id.clone_from(&event.session_id);
            self.granted = false;
            self.foreground = None;
            self.last = None;
        }
        let (app, window, at) = match &event.change {
            Change::AccessibilityPermission { granted } => {
                self.granted = *granted;
                self.last = None;
                return None;
            }
            Change::AppActivated { app } => {
                self.foreground = Some(app.clone());
                self.last = None;
                return None;
            }
            Change::TableRead {
                app,
                window_title,
                table,
            } if self.observes(app) => (app, window_title, row(table)?),
            Change::FieldFocused {
                app,
                window_title,
                field,
            } if self.observes(app) && !is_numbers(app) && !field.is_secure() => {
                let label = field
                    .label
                    .clone()
                    .filter(|label| !label.trim().is_empty())?;
                (app, window_title, Spot::Field { label })
            }
            Change::FileSelected { app, path } if self.observes(app) && !path.ends_with('/') => {
                let (folder, name) = inside(self.config.file_root()?, Path::new(path))?;
                (app, &None, Spot::File { folder, name })
            }
            _ => return None,
        };
        let here = (window.clone(), at.clone());
        if self.last.as_ref() == Some(&here) {
            return None;
        }
        self.last = Some(here);
        Some(Presence {
            session_id: event.session_id.clone(),
            at_ms: event.observed_at_ms,
            app: ChangeApp::from(app),
            window: window.clone(),
            at,
        })
    }

    fn observes(&self, app: &AppIdentity) -> bool {
        self.granted && self.foreground.as_ref() == Some(app) && !self.config.denies(app)
    }
}

fn row(table: &TableSnapshot) -> Option<Spot> {
    let selection = table.selection?;
    if selection.rows != 1 || selection.row < table.header_rows {
        return None;
    }
    let key = key_column(table)?;
    Some(Spot::Row {
        document: table.document.clone(),
        table: table.table.clone(),
        row_key: cell(table, selection.row, key)?.to_owned(),
    })
}

struct OpenField {
    app: AppIdentity,
    window: Option<String>,
    label: Option<String>,
    role: Option<String>,
    before: String,
    latest: String,
}

struct Snapshot {
    window: Option<String>,
    table: TableSnapshot,
}

pub struct Changes {
    config: ChangeConfig,
    session_id: String,
    last: u64,
    emitted: u64,
    granted: bool,
    foreground: Option<AppIdentity>,
    field: Option<OpenField>,
    snapshot: Option<Snapshot>,
}

impl Changes {
    pub fn new(config: ChangeConfig) -> Self {
        Self {
            config,
            session_id: String::new(),
            last: 0,
            emitted: 0,
            granted: false,
            foreground: None,
            field: None,
            snapshot: None,
        }
    }

    pub fn interrupt(&mut self) {
        self.field = None;
        self.snapshot = None;
    }

    pub fn observe(&mut self, event: &Observation) -> Vec<ChangeEvent> {
        if event.schema_version != 1 {
            self.restart(String::new());
            return Vec::new();
        }
        if self.session_id != event.session_id {
            self.restart(event.session_id.clone());
        } else if event.sequence <= self.last {
            return Vec::new();
        } else if event.sequence != self.last + 1 {
            self.interrupt();
        }
        self.last = event.sequence;
        let edits = self.edits(&event.change);
        edits
            .into_iter()
            .map(|(app, window, change)| {
                self.emitted += 1;
                ChangeEvent {
                    session_id: event.session_id.clone(),
                    sequence: self.emitted,
                    at_ms: event.observed_at_ms,
                    app: ChangeApp::from(&app),
                    window,
                    change,
                }
            })
            .collect()
    }

    fn restart(&mut self, session_id: String) {
        self.interrupt();
        self.session_id = session_id;
        self.last = 0;
        self.emitted = 0;
        self.granted = false;
        self.foreground = None;
    }

    fn edits(&mut self, change: &Change) -> Vec<(AppIdentity, Option<String>, Edit)> {
        match change {
            Change::AccessibilityPermission { granted } => {
                self.granted = *granted;
                self.interrupt();
                Vec::new()
            }
            Change::AppActivated { app } => {
                let committed = self.commit();
                self.snapshot = None;
                self.foreground = Some(app.clone());
                committed.into_iter().collect()
            }
            Change::AccessibilityUnavailable { app, .. } if self.is_foreground(app) => {
                self.interrupt();
                Vec::new()
            }
            Change::WindowFocused { app, title } if self.is_foreground(app) => {
                let left = self
                    .field
                    .as_ref()
                    .is_some_and(|field| field.app == *app && field.window != *title);
                if left {
                    self.commit().into_iter().collect()
                } else {
                    Vec::new()
                }
            }
            Change::FieldFocused {
                app,
                window_title,
                field,
            } if self.observes(app) => {
                let committed = self.commit();
                self.field = self
                    .open(app, window_title, field)
                    .filter(|_| !is_numbers(app));
                committed.into_iter().collect()
            }
            Change::FieldValue { app, value } if self.observes(app) => {
                if let (Some(field), Some(value)) = (&mut self.field, value)
                    && field.app == *app
                {
                    field.latest.clone_from(value);
                }
                Vec::new()
            }
            Change::FieldLeft { app, value } if self.observes(app) => {
                if let (Some(field), Some(value)) = (&mut self.field, value)
                    && field.app == *app
                {
                    field.latest.clone_from(value);
                }
                self.commit().into_iter().collect()
            }
            Change::TableRead {
                app,
                window_title,
                table,
            } if self.observes(app) => {
                let previous = self.snapshot.replace(Snapshot {
                    window: window_title.clone(),
                    table: table.clone(),
                });
                previous
                    .map(|previous| {
                        diff(&previous.table, table, self.config.numbers_document_ids)
                            .into_iter()
                            .map(|edit| (app.clone(), previous.window.clone(), edit))
                            .collect()
                    })
                    .unwrap_or_default()
            }
            Change::FileMoved { from, to } => {
                let Some(app) = self
                    .foreground
                    .clone()
                    .filter(|app| !self.config.denies(app))
                else {
                    return Vec::new();
                };
                self.config
                    .file_root()
                    .and_then(|root| file_move(root, Path::new(from), Path::new(to)))
                    .map(|edit| (app, None, edit))
                    .into_iter()
                    .collect()
            }
            _ => Vec::new(),
        }
    }

    fn is_foreground(&self, app: &AppIdentity) -> bool {
        self.foreground.as_ref() == Some(app)
    }

    fn observes(&self, app: &AppIdentity) -> bool {
        self.granted && self.is_foreground(app) && !self.config.denies(app)
    }

    fn open(&self, app: &AppIdentity, window: &Option<String>, field: &Field) -> Option<OpenField> {
        if field.is_secure() {
            return None;
        }
        let before = field.value.clone()?;
        Some(OpenField {
            app: app.clone(),
            window: window.clone(),
            label: field.label.clone(),
            role: field.role.clone(),
            latest: before.clone(),
            before,
        })
    }

    fn commit(&mut self) -> Option<(AppIdentity, Option<String>, Edit)> {
        let field = self.field.take()?;
        if field.before == field.latest {
            return None;
        }
        Some((
            field.app,
            field.window,
            Edit::Field {
                label: field.label,
                role: field.role,
                before: field.before,
                after: field.latest,
            },
        ))
    }
}

fn is_numbers(app: &AppIdentity) -> bool {
    app.bundle_id
        .as_deref()
        .is_some_and(|id| NUMBERS_APPS.contains(&id))
}

fn diff(before: &TableSnapshot, after: &TableSnapshot, stable_keys: bool) -> Vec<Edit> {
    let Some(selection) = before.selection else {
        return Vec::new();
    };
    let same_shape = before.rows.len() == after.rows.len()
        && before
            .rows
            .iter()
            .zip(&after.rows)
            .all(|(old, new)| old.len() == new.len());
    if before.document != after.document
        || before.table != after.table
        || before.header_rows != after.header_rows
        || !same_shape
    {
        return Vec::new();
    }
    let Some(key) = key_column(before) else {
        return Vec::new();
    };
    let mut edits = Vec::new();
    for row in selection.row.max(before.header_rows)..selection.row + selection.rows {
        for column in selection.column..selection.column + selection.columns {
            let (Some(old), Some(new), Some(row_key)) = (
                cell(before, row, column),
                cell(after, row, column),
                cell(before, row, key),
            ) else {
                continue;
            };
            if old != new && (!stable_keys || cell(after, row, key) == Some(row_key)) {
                edits.push(Edit::Cell {
                    document: before.document.clone(),
                    table: before.table.clone(),
                    row_key: row_key.to_owned(),
                    column: header(before, column),
                    before: old.to_owned(),
                    after: new.to_owned(),
                });
            }
        }
    }
    edits
}

fn cell(table: &TableSnapshot, row: usize, column: usize) -> Option<&str> {
    table.rows.get(row)?.get(column).map(String::as_str)
}

fn key_column(table: &TableSnapshot) -> Option<usize> {
    let body = table.rows.get(table.header_rows..)?;
    let width = body.first()?.len();
    (0..width).find(|&column| {
        let mut seen = HashSet::new();
        body.iter().all(|row| {
            row.get(column)
                .is_some_and(|value| !value.is_empty() && seen.insert(value.as_str()))
        })
    })
}

fn header(table: &TableSnapshot, column: usize) -> String {
    table
        .header_rows
        .checked_sub(1)
        .and_then(|_| cell(table, 0, column))
        .filter(|text| !text.is_empty())
        .map_or_else(|| letters(column), str::to_owned)
}

fn letters(column: usize) -> String {
    let mut name = Vec::new();
    let mut rest = column + 1;
    while rest > 0 {
        rest -= 1;
        name.push(b'A' + (rest % 26) as u8);
        rest /= 26;
    }
    name.reverse();
    String::from_utf8(name).unwrap_or_default()
}

fn file_move(root: &Path, from: &Path, to: &Path) -> Option<Edit> {
    let (from_folder, name) = inside(root, from)?;
    let (to_folder, moved) = inside(root, to)?;
    (name == moved && from_folder != to_folder).then_some(Edit::FileMove {
        name,
        from_folder,
        to_folder,
    })
}

fn inside(root: &Path, path: &Path) -> Option<(String, String)> {
    let mut parts = path
        .strip_prefix(root)
        .ok()?
        .components()
        .map(|component| match component {
            Component::Normal(part) => part.to_str().filter(|part| visible(part)),
            _ => None,
        })
        .collect::<Option<Vec<_>>>()?;
    if parts.first() == Some(&"Library") {
        return None;
    }
    let name = parts.pop()?;
    if TEMPORARY_SUFFIXES
        .iter()
        .any(|suffix| name.ends_with(suffix))
        || name.starts_with("~$")
    {
        return None;
    }
    Some((parts.join("/"), name.to_owned()))
}

fn visible(part: &str) -> bool {
    !part.is_empty() && !part.starts_with('.')
}
