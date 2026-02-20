//! Scoped clipboard system (agent/project/system).
//!
//! ClipboardManager - copy, cut, paste, list, search
//! Scopes: agent (session-only), project (SQLite), system (SQLite)
//! TODO: Implement - in-memory for v1, SQLite later

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ClipboardScope {
    Agent,
    Project,
    System,
}

/// Clipboard entry.
#[derive(Debug, Clone)]
pub struct ClipboardEntry {
    pub key: String,
    pub content: String,
    pub scope: ClipboardScope,
    pub source: Option<String>,
    pub short_description: Option<String>,
}

/// Manages clipboard operations.
/// TODO: Implement - copy, cut, paste, list, search.
pub struct ClipboardManager {}

impl ClipboardManager {
    pub fn new() -> Self {
        Self {}
    }

    pub fn copy(
        &mut self,
        _source: &str,
        _key: &str,
        _scope: ClipboardScope,
        _content: &str,
    ) -> anyhow::Result<()> {
        anyhow::bail!("ClipboardManager::copy not yet implemented")
    }

    pub fn paste(&mut self, _key: &str, _target: &str, _scope: ClipboardScope) -> anyhow::Result<String> {
        anyhow::bail!("ClipboardManager::paste not yet implemented")
    }
}
