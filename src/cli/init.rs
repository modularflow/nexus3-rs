//! Init commands — create ~/.nexus3/ or ./.nexus3/ with default config.
//!
//! `nexus3 init-global [--force]` — global config
//! `/init [FILENAME] [--force] [--global]` — REPL command

use std::path::{Path, PathBuf};

use crate::defaults::{DEFAULT_CONFIG_JSON, DEFAULT_SYSTEM_PROMPT};

const NEXUS_MD_TEMPLATE: &str = "\
# Agent Instructions

You are NEXUS3, an AI-powered CLI agent.

<!-- Add your custom instructions below -->
";

const MCP_JSON_TEMPLATE: &str = "{}";

const LOCAL_CONFIG_TEMPLATE: &str = "{}";

fn safe_write(path: &Path, content: &str) -> Result<(), String> {
    if path.is_symlink() {
        return Err(format!(
            "Refusing to write to symlink: {}",
            path.display()
        ));
    }
    std::fs::write(path, content)
        .map_err(|e| format!("Failed to write {}: {e}", path.display()))
}

fn safe_mkdir(path: &Path) -> Result<(), String> {
    if path.is_symlink() {
        return Err(format!(
            "Refusing to create directory at symlink: {}",
            path.display()
        ));
    }
    std::fs::create_dir_all(path)
        .map_err(|e| format!("Failed to create directory {}: {e}", path.display()))
}

/// Get the global nexus3 directory (~/.nexus3/).
pub fn global_dir() -> Option<PathBuf> {
    dirs::home_dir().map(|h| h.join(".nexus3"))
}

/// Initialize ~/.nexus3/ with default configuration.
pub fn init_global(force: bool) -> (bool, String) {
    let dir = match global_dir() {
        Some(d) => d,
        None => return (false, "Cannot determine home directory".into()),
    };

    if dir.exists() && !force {
        return (
            false,
            format!(
                "Directory already exists: {}\nUse --force to overwrite.",
                dir.display()
            ),
        );
    }

    if let Err(e) = safe_mkdir(&dir) {
        return (false, e);
    }

    // NEXUS.md — user template (not the full system prompt)
    if let Err(e) = safe_write(&dir.join("NEXUS.md"), NEXUS_MD_TEMPLATE) {
        return (false, e);
    }

    // config.json — default config
    if let Err(e) = safe_write(&dir.join("config.json"), DEFAULT_CONFIG_JSON) {
        return (false, e);
    }

    // mcp.json — empty
    if let Err(e) = safe_write(&dir.join("mcp.json"), MCP_JSON_TEMPLATE) {
        return (false, e);
    }

    // sessions/
    if let Err(e) = safe_mkdir(&dir.join("sessions")) {
        return (false, e);
    }

    (true, format!("Initialized global configuration at {}", dir.display()))
}

/// Initialize ./.nexus3/ for the current project.
pub fn init_local(cwd: &Path, force: bool, filename: &str) -> (bool, String) {
    let dir = cwd.join(".nexus3");

    if dir.exists() && !force {
        return (
            false,
            format!(
                "Directory already exists: {}\nUse /init --force to overwrite.",
                dir.display()
            ),
        );
    }

    if let Err(e) = safe_mkdir(&dir) {
        return (false, e);
    }

    // Instruction file (AGENTS.md, NEXUS.md, or CLAUDE.md)
    if let Err(e) = safe_write(&dir.join(filename), NEXUS_MD_TEMPLATE) {
        return (false, e);
    }

    // config.json
    if let Err(e) = safe_write(&dir.join("config.json"), LOCAL_CONFIG_TEMPLATE) {
        return (false, e);
    }

    // mcp.json
    if let Err(e) = safe_write(&dir.join("mcp.json"), MCP_JSON_TEMPLATE) {
        return (false, e);
    }

    (true, format!("Initialized project configuration at {}", dir.display()))
}

// Suppress unused import warning — DEFAULT_SYSTEM_PROMPT is available for future use
const _: &str = DEFAULT_SYSTEM_PROMPT;
