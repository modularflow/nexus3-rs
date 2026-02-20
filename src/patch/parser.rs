//! Parse unified diff format.
//!
//! Returns hunks with file path, line ranges, additions/deletions.
//! TODO: Implement - parse ---/+++, @@, +/-, no-newline.

/// Parsed hunk from a unified diff.
#[derive(Debug, Clone)]
pub struct Hunk {
    pub old_start: usize,
    pub old_count: usize,
    pub new_start: usize,
    pub new_count: usize,
    pub lines: Vec<HunkLine>,
}

#[derive(Debug, Clone)]
pub enum HunkLine {
    Context(String),
    Addition(String),
    Deletion(String),
}

/// Parse unified diff text.
pub fn parse_unified_diff(_diff: &str) -> anyhow::Result<Vec<Hunk>> {
    anyhow::bail!("parse_unified_diff not yet implemented")
}
