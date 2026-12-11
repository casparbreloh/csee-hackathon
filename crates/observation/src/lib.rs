//! Desktop event collection, parsing, normalization and filtering.
//!
//! Emits workflow triggers without planning or performing desktop actions.
//! Platform-specific observation sources belong here, not in the agent crate.

pub mod capture;
pub mod inspector;
pub mod loan_trigger;
