//! Desktop event collection, parsing, normalization and filtering.
//!
//! Reports what happened without deciding which task to perform.
//! Platform-specific observation sources belong here, not in the agent crate.

pub mod capture;
pub mod inspector;
