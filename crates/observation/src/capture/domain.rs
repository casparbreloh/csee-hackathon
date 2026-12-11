use serde::{Deserialize, Serialize};

/// The process ID distinguishes multiple instances of the same application.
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
    /// Ordinary editable values are context, not implicitly private.
    /// Secure text fields are never read by the native collector.
    pub value: Option<String>,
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

/// Versioned, JSON-serializable event contract for consumers and later recordings.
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
    /// None means no permission report has arrived yet.
    pub accessibility_granted: Option<bool>,
    pub accessibility_error: Option<String>,
    pub updated_at_ms: Option<u64>,
}
