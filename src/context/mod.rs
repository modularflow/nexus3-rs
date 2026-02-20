//! Context loading, token counting, compaction, git context.
//!
//! ContextLoader: layered instruction files.
//! ContextManager: system prompt, history, token budget.
//! TokenCounter: estimate tokens (heuristic).
//! Compaction: summarize old messages when budget exceeded.
//! GitContext: detect git repo and inject status.

pub mod compaction;
pub mod git_context;
pub mod loader;
pub mod manager;
pub mod token_counter;

pub use compaction::*;
pub use loader::{load_context, get_system_info, InstructionLayer, LoadedContext};
pub use manager::*;
pub use token_counter::*;
