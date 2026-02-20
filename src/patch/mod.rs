//! Unified diff parsing and application.
//!
//! parse_unified_diff - parse diff text
//! apply_patch - apply to file (strict/tolerant/fuzzy modes)
//! validate - check patch applicability

pub mod applier;
pub mod parser;

pub use applier::*;
pub use parser::*;
