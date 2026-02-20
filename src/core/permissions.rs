//! Permission system for NEXUS3 agents.
//!
//! PermissionLevel: yolo | trusted | sandboxed
//! AgentPermissions: runtime permission state per agent
//! ToolPermission: per-tool configuration (paths, disabled, targets)

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;

/// Permission level — controls path access, confirmations, tool availability.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PermissionLevel {
    Yolo,
    Trusted,
    Sandboxed,
}

impl PermissionLevel {
    /// Parse from string (case-insensitive).
    pub fn from_str_loose(s: &str) -> Result<Self, String> {
        match s.to_lowercase().as_str() {
            "yolo" => Ok(Self::Yolo),
            "trusted" => Ok(Self::Trusted),
            "sandboxed" => Ok(Self::Sandboxed),
            _ => Err(format!(
                "Invalid permission level: '{s}'. Valid: yolo, trusted, sandboxed"
            )),
        }
    }

    /// Whether this level can create agents at the given child level (ceiling enforcement).
    pub fn can_create_child(&self, child: PermissionLevel) -> bool {
        match self {
            Self::Yolo => true,
            Self::Trusted => child == Self::Sandboxed,
            Self::Sandboxed => child == Self::Sandboxed,
        }
    }
}

impl std::fmt::Display for PermissionLevel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Yolo => write!(f, "yolo"),
            Self::Trusted => write!(f, "trusted"),
            Self::Sandboxed => write!(f, "sandboxed"),
        }
    }
}

/// Per-tool permission configuration.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ToolPermission {
    pub disabled: bool,
    pub allowed_paths: Option<Vec<PathBuf>>,
    pub allowed_write_paths: Option<Vec<PathBuf>>,
    pub allowed_targets: Option<Vec<String>>,
}

/// Runtime permission state for an agent.
#[derive(Debug, Clone)]
pub struct AgentPermissions {
    pub level: PermissionLevel,
    pub preset_name: String,
    pub disabled_tools: Vec<String>,
    pub tool_permissions: HashMap<String, ToolPermission>,
}

impl AgentPermissions {
    /// Create from a preset name and level.
    pub fn new(level: PermissionLevel, preset_name: &str) -> Self {
        Self {
            level,
            preset_name: preset_name.to_string(),
            disabled_tools: Vec::new(),
            tool_permissions: HashMap::new(),
        }
    }

    /// Check if a tool is enabled for this agent.
    pub fn is_tool_enabled(&self, tool_name: &str) -> bool {
        if self.disabled_tools.contains(&tool_name.to_string()) {
            return false;
        }
        self.tool_permissions
            .get(tool_name)
            .map(|p| !p.disabled)
            .unwrap_or(true)
    }

    /// Resolve allowed paths for a specific tool.
    pub fn get_tool_allowed_paths(&self, tool_name: &str) -> Option<&Vec<PathBuf>> {
        self.tool_permissions
            .get(tool_name)
            .and_then(|p| p.allowed_paths.as_ref())
    }

    /// Check if the agent can target a specific agent ID.
    pub fn can_target(&self, tool_name: &str, target_id: &str) -> bool {
        match self.tool_permissions.get(tool_name) {
            Some(perm) => match &perm.allowed_targets {
                None => true,
                Some(targets) => targets.iter().any(|t| t == target_id),
            },
            None => true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_permission_level_from_str() {
        assert_eq!(
            PermissionLevel::from_str_loose("yolo").unwrap(),
            PermissionLevel::Yolo
        );
        assert_eq!(
            PermissionLevel::from_str_loose("TRUSTED").unwrap(),
            PermissionLevel::Trusted
        );
        assert_eq!(
            PermissionLevel::from_str_loose("Sandboxed").unwrap(),
            PermissionLevel::Sandboxed
        );
        assert!(PermissionLevel::from_str_loose("invalid").is_err());
    }

    #[test]
    fn test_ceiling_enforcement() {
        assert!(PermissionLevel::Yolo.can_create_child(PermissionLevel::Sandboxed));
        assert!(PermissionLevel::Yolo.can_create_child(PermissionLevel::Trusted));
        assert!(PermissionLevel::Trusted.can_create_child(PermissionLevel::Sandboxed));
        assert!(!PermissionLevel::Trusted.can_create_child(PermissionLevel::Trusted));
        assert!(!PermissionLevel::Sandboxed.can_create_child(PermissionLevel::Trusted));
    }

    #[test]
    fn test_tool_enabled() {
        let mut perms = AgentPermissions::new(PermissionLevel::Trusted, "trusted");
        assert!(perms.is_tool_enabled("read_file"));

        perms.disabled_tools.push("write_file".to_string());
        assert!(!perms.is_tool_enabled("write_file"));
        assert!(perms.is_tool_enabled("read_file"));
    }

    #[test]
    fn test_target_restriction() {
        let mut perms = AgentPermissions::new(PermissionLevel::Sandboxed, "sandboxed");
        perms.tool_permissions.insert(
            "nexus_send".to_string(),
            ToolPermission {
                allowed_targets: Some(vec!["parent".to_string()]),
                ..Default::default()
            },
        );

        assert!(perms.can_target("nexus_send", "parent"));
        assert!(!perms.can_target("nexus_send", "other-agent"));
        assert!(perms.can_target("read_file", "anyone")); // No restriction on read_file
    }
}
