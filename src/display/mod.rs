//! Display/terminal output.
//!
//! DisplayManager - activity, live session
//! StreamingDisplay - content deltas, tool states
//! Theme - colors, prefixes
//! SummaryBar - activity segments

pub mod manager;
pub mod streaming;
pub mod theme;

pub use manager::*;
pub use streaming::*;
pub use theme::*;
