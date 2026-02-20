//! Bundled default files.
//!
//! Embeds NEXUS-DEFAULT.md and config.json at compile time via include_str!().
//! The binary is self-contained — no runtime file discovery needed for defaults.

/// Default system prompt shipped with the binary.
pub const DEFAULT_SYSTEM_PROMPT: &str = include_str!("NEXUS-DEFAULT.md");

/// Default configuration JSON shipped with the binary.
pub const DEFAULT_CONFIG_JSON: &str = include_str!("config.json");
