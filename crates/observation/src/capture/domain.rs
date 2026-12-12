use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppIdentity {
    pub pid: u32,
    pub bundle_id: Option<String>,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FocusedElement {
    pub role: Option<String>,
    pub label: Option<String>,
    pub value: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Field {
    pub role: Option<String>,
    pub subrole: Option<String>,
    pub label: Option<String>,
    pub value: Option<String>,
}

impl Field {
    pub fn is_secure(&self) -> bool {
        self.subrole.as_deref() == Some(SECURE_TEXT_FIELD)
            || self.role.as_deref() == Some(SECURE_TEXT_FIELD)
    }
}

pub const SECURE_TEXT_FIELD: &str = "AXSecureTextField";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CellRange {
    pub row: usize,
    pub column: usize,
    pub rows: usize,
    pub columns: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TableSnapshot {
    pub document: String,
    pub table: String,
    pub header_rows: usize,
    pub selection: Option<CellRange>,
    pub rows: Vec<Vec<String>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", content = "value", rename_all = "snake_case")]
pub enum Selection {
    Unknown,
    Empty,
    Selected(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Change {
    AccessibilityPermission {
        granted: bool,
    },
    AppActivated {
        app: AppIdentity,
    },
    WindowFocused {
        app: AppIdentity,
        title: Option<String>,
    },
    ElementFocused {
        app: AppIdentity,
        element: Option<FocusedElement>,
    },
    AccessibilityUnavailable {
        app: AppIdentity,
        reason: String,
    },
    SelectionChanged {
        app: AppIdentity,
        window_title: Option<String>,
        selection: Selection,
    },
    FieldFocused {
        app: AppIdentity,
        window_title: Option<String>,
        field: Field,
    },
    FieldValue {
        app: AppIdentity,
        value: Option<String>,
    },
    FieldLeft {
        app: AppIdentity,
        value: Option<String>,
    },
    TableRead {
        app: AppIdentity,
        window_title: Option<String>,
        table: TableSnapshot,
    },
    FileMoved {
        from: String,
        to: String,
    },
    FileSelected {
        app: AppIdentity,
        path: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NativeEvent {
    pub observed_at_ms: u64,
    #[serde(flatten)]
    pub change: Change,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    LiveMacos,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Observation {
    pub schema_version: u32,
    pub session_id: String,
    pub event_id: String,
    pub sequence: u64,
    pub observed_at_ms: u64,
    pub captured_at_ms: u64,
    pub source: Source,
    #[serde(flatten)]
    pub change: Change,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Context {
    pub app: Option<AppIdentity>,
    pub window_title: Option<String>,
    pub element: Option<FocusedElement>,
    pub accessibility_granted: Option<bool>,
    pub accessibility_error: Option<String>,
    pub updated_at_ms: Option<u64>,
}
