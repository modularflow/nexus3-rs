//! Built-in skills: file operations, execution, search, git, structured, nexus.

pub mod exec;
pub mod file_ops;
pub mod git;
pub mod nexus;
pub mod search;
pub mod structured;

use crate::skill::registry::SkillRegistry;

/// Register all built-in skills into a registry.
pub fn register_all(registry: &mut SkillRegistry) {
    file_ops::register(registry);
    exec::register(registry);
    search::register(registry);
    git::register(registry);
    structured::register(registry);
    nexus::register(registry);
}
