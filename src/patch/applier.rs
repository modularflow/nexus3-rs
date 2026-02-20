//! Apply unified diff to file.
//!
//! Modes: strict (exact match), tolerant (fuzzy), dry_run
//! Returns success/failure with applied hunks.

/// Apply parsed patch to target file.
/// TODO: Implement - read file, apply hunks, write.
pub fn apply_patch(
    _target_path: &std::path::Path,
    _hunks: &[crate::patch::parser::Hunk],
    _mode: ApplyMode,
    _dry_run: bool,
) -> anyhow::Result<ApplyResult> {
    anyhow::bail!("apply_patch not yet implemented")
}

#[derive(Debug, Clone, Copy)]
pub enum ApplyMode {
    Strict,
    Tolerant,
    Fuzzy,
}

#[derive(Debug)]
pub struct ApplyResult {
    pub applied_hunks: usize,
    pub failed_hunks: usize,
}
