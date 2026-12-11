//! Desktop event collection, parsing, normalization and filtering.
//!
//! Emits workflow triggers without planning or performing desktop actions.
//! Platform-specific observation sources belong here, not in the agent crate.

pub mod capture;
pub mod inspector;
pub mod loan_trigger;
pub mod purchase_trigger;

#[derive(Clone, Debug, serde::Deserialize, serde::Serialize)]
pub struct Activity {
    pub time_ms: u64,
    pub app: String,
    pub item: String,
    pub activity: String,
}
