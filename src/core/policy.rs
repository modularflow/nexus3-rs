//! Permission policy primitives.
//!
//! PermissionPolicy: path and action restrictions per agent.
//! ConfirmationResult: user responses to TRUSTED mode prompts.
//! Action sets: DESTRUCTIVE_ACTIONS, SAFE_ACTIONS, SANDBOXED_DISABLED_TOOLS.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use serde::{Deserialize, Serialize};

use crate::core::permissions::PermissionLevel;

/// Result of a confirmation prompt in TRUSTED mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConfirmationResult {
    Deny,
    AllowOnce,
    AllowFile,
    AllowWriteDirectory,
    AllowExecCwd,
    AllowExecGlobal,
}

/// Tools that always require confirmation in TRUSTED mode.
pub static DESTRUCTIVE_ACTIONS: LazyLock<HashSet<&'static str>> = LazyLock::new(|| {
    [
        "write",
        "delete",
        "remove",
        "overwrite",
        "execute",
        "run_command",
        "shutdown",
        "write_file",
        "edit_file",
        "append_file",
        "regex_replace",
        "copy_file",
        "rename",
        "mkdir",
        "bash_safe",
        "shell_unsafe",
        "run_python",
        "nexus_destroy",
        "nexus_shutdown",
    ]
    .into_iter()
    .collect()
});

/// Actions always allowed without confirmation.
pub static SAFE_ACTIONS: LazyLock<HashSet<&'static str>> = LazyLock::new(|| {
    ["read", "list", "status", "search", "glob", "grep"]
        .into_iter()
        .collect()
});

/// Network-related actions (restricted in SANDBOXED mode).
pub static NETWORK_ACTIONS: LazyLock<HashSet<&'static str>> = LazyLock::new(|| {
    ["http_request", "send_message", "connect"]
        .into_iter()
        .collect()
});

/// Tools completely disabled in SANDBOXED mode.
pub static SANDBOXED_DISABLED_TOOLS: LazyLock<HashSet<&'static str>> = LazyLock::new(|| {
    [
        "bash_safe",
        "shell_unsafe",
        "run_python",
        "nexus_send",
        "nexus_create",
        "nexus_destroy",
        "nexus_shutdown",
        "nexus_cancel",
        "nexus_status",
    ]
    .into_iter()
    .collect()
});

/// Permission policy for an agent.
///
/// Controls what actions an agent can perform based on its permission level
/// and configured path restrictions.
///
/// `allowed_paths` semantics:
/// - `None` → unrestricted access (any path)
/// - `Some(vec![])` → deny ALL paths
/// - `Some(vec![...])` → only within listed directories
#[derive(Debug, Clone)]
pub struct PermissionPolicy {
    pub level: PermissionLevel,
    pub allowed_paths: Option<Vec<PathBuf>>,
    pub blocked_paths: Vec<PathBuf>,
    pub cwd: PathBuf,
    pub frozen: bool,
}

impl PermissionPolicy {
    /// Create policy from permission level with appropriate defaults.
    pub fn from_level(level: PermissionLevel, cwd: PathBuf) -> Self {
        match level {
            PermissionLevel::Sandboxed => Self {
                level,
                allowed_paths: Some(vec![cwd.clone()]),
                blocked_paths: Vec::new(),
                cwd,
                frozen: true,
            },
            PermissionLevel::Trusted => Self {
                level,
                allowed_paths: None,
                blocked_paths: Vec::new(),
                cwd,
                frozen: false,
            },
            PermissionLevel::Yolo => Self {
                level,
                allowed_paths: None,
                blocked_paths: Vec::new(),
                cwd,
                frozen: false,
            },
        }
    }

    /// Check if path is within the working directory.
    ///
    /// Handles non-existent files by resolving the parent directory.
    pub fn is_within_cwd(&self, path: &Path) -> bool {
        let joined = if path.is_absolute() {
            path.to_path_buf()
        } else {
            self.cwd.join(path)
        };

        // Try canonicalize; if file doesn't exist, canonicalize parent + filename
        let resolved = match joined.canonicalize() {
            Ok(r) => r,
            Err(_) => {
                if let Some(parent) = joined.parent() {
                    match parent.canonicalize() {
                        Ok(pr) => match joined.file_name() {
                            Some(name) => pr.join(name),
                            None => return false,
                        },
                        Err(_) => return false,
                    }
                } else {
                    return false;
                }
            }
        };

        match self.cwd.canonicalize() {
            Ok(cwd_resolved) => resolved.starts_with(&cwd_resolved),
            Err(_) => false,
        }
    }

    /// Check if reading this path is allowed.
    pub fn can_read_path(&self, path: &Path) -> bool {
        if self.is_path_blocked(path) {
            return false;
        }
        self.is_path_allowed(path)
    }

    /// Check if writing to this path is allowed (ignoring confirmations).
    pub fn can_write_path(&self, path: &Path) -> bool {
        if self.is_path_blocked(path) {
            return false;
        }
        if self.level == PermissionLevel::Sandboxed {
            return self.is_path_allowed(path);
        }
        true
    }

    /// Check if network access is allowed.
    pub fn can_network(&self) -> bool {
        self.level != PermissionLevel::Sandboxed
    }

    /// Check if this action requires user confirmation.
    ///
    /// YOLO: never. SANDBOXED: never (enforces sandbox instead). TRUSTED: destructive outside CWD.
    pub fn requires_confirmation(&self, action: &str, path: Option<&Path>) -> bool {
        let action_lower = action.to_lowercase();

        if self.level == PermissionLevel::Yolo || self.level == PermissionLevel::Sandboxed {
            return false;
        }

        // TRUSTED mode
        if SAFE_ACTIONS.contains(action_lower.as_str()) {
            return false;
        }

        if !DESTRUCTIVE_ACTIONS.contains(action_lower.as_str()) {
            return false;
        }

        // shell_UNSAFE always requires confirmation
        if action_lower == "shell_unsafe" {
            return true;
        }

        // Execution tools always require confirmation in TRUSTED
        if matches!(action_lower.as_str(), "bash_safe" | "run_python") {
            return true;
        }

        // Path-based tools: within CWD is auto-allowed
        if let Some(path) = path {
            if self.is_within_cwd(path) {
                return false;
            }
        }

        true
    }

    /// Check if an action is allowed at all (regardless of confirmation).
    pub fn allows_action(&self, action: &str) -> bool {
        if self.level == PermissionLevel::Sandboxed {
            if SANDBOXED_DISABLED_TOOLS.contains(action.to_lowercase().as_str()) {
                return false;
            }
        }
        true
    }

    /// Serialize to a JSON-compatible map.
    pub fn to_dict(&self) -> serde_json::Value {
        let mut map = serde_json::Map::new();
        map.insert(
            "level".to_string(),
            serde_json::Value::String(format!("{:?}", self.level).to_lowercase()),
        );
        map.insert(
            "cwd".to_string(),
            serde_json::Value::String(self.cwd.display().to_string()),
        );
        map.insert(
            "frozen".to_string(),
            serde_json::Value::Bool(self.frozen),
        );
        if let Some(ref allowed) = self.allowed_paths {
            let paths: Vec<serde_json::Value> = allowed
                .iter()
                .map(|p| serde_json::Value::String(p.display().to_string()))
                .collect();
            map.insert("allowed_paths".to_string(), serde_json::Value::Array(paths));
        }
        if !self.blocked_paths.is_empty() {
            let paths: Vec<serde_json::Value> = self
                .blocked_paths
                .iter()
                .map(|p| serde_json::Value::String(p.display().to_string()))
                .collect();
            map.insert("blocked_paths".to_string(), serde_json::Value::Array(paths));
        }
        serde_json::Value::Object(map)
    }

    fn is_path_blocked(&self, path: &Path) -> bool {
        if self.blocked_paths.is_empty() {
            return false;
        }
        let resolved = match path.canonicalize() {
            Ok(r) => r,
            Err(_) => return false,
        };
        for blocked in &self.blocked_paths {
            if let Ok(blocked_resolved) = blocked.canonicalize() {
                if resolved.starts_with(&blocked_resolved) {
                    return true;
                }
            }
        }
        false
    }

    fn is_path_allowed(&self, path: &Path) -> bool {
        let allowed = match &self.allowed_paths {
            None => return true,
            Some(a) if a.is_empty() => return false,
            Some(a) => a,
        };

        let resolved = match path.canonicalize() {
            Ok(r) => r,
            Err(_) => {
                // For non-existent files, try resolving parent
                if let Some(parent) = path.parent() {
                    match parent.canonicalize() {
                        Ok(pr) => {
                            if let Some(name) = path.file_name() {
                                pr.join(name)
                            } else {
                                return false;
                            }
                        }
                        Err(_) => return false,
                    }
                } else {
                    return false;
                }
            }
        };

        for allowed_path in allowed {
            if let Ok(allowed_resolved) = allowed_path.canonicalize() {
                if resolved.starts_with(&allowed_resolved) {
                    return true;
                }
            }
        }
        false
    }
}

impl std::fmt::Display for PermissionPolicy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "PermissionPolicy(level={:?}, cwd={}", self.level, self.cwd.display())?;
        if let Some(ref allowed) = self.allowed_paths {
            let paths: Vec<String> = allowed.iter().map(|p| p.display().to_string()).collect();
            write!(f, ", allowed_paths=[{}]", paths.join(", "))?;
        }
        if !self.blocked_paths.is_empty() {
            let paths: Vec<String> =
                self.blocked_paths.iter().map(|p| p.display().to_string()).collect();
            write!(f, ", blocked_paths=[{}]", paths.join(", "))?;
        }
        if self.frozen {
            write!(f, ", frozen=true")?;
        }
        write!(f, ")")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_yolo_no_confirmation() {
        let cwd = std::env::current_dir().unwrap();
        let policy = PermissionPolicy::from_level(PermissionLevel::Yolo, cwd);
        assert!(!policy.requires_confirmation("write_file", None));
        assert!(!policy.requires_confirmation("shell_unsafe", None));
    }

    #[test]
    fn test_sandboxed_disabled_tools() {
        let cwd = std::env::current_dir().unwrap();
        let policy = PermissionPolicy::from_level(PermissionLevel::Sandboxed, cwd);
        assert!(!policy.allows_action("bash_safe"));
        assert!(!policy.allows_action("run_python"));
        assert!(!policy.allows_action("nexus_create"));
        assert!(policy.allows_action("read_file"));
        assert!(policy.allows_action("glob"));
    }

    #[test]
    fn test_sandboxed_paths_restricted() {
        let cwd = std::env::current_dir().unwrap();
        let policy = PermissionPolicy::from_level(PermissionLevel::Sandboxed, cwd.clone());
        assert!(policy.can_read_path(&cwd.join("test.txt")));
        assert!(policy.frozen);
    }

    #[test]
    fn test_trusted_cwd_auto_allowed() {
        let cwd = std::env::current_dir().unwrap();
        let policy = PermissionPolicy::from_level(PermissionLevel::Trusted, cwd.clone());
        let path_in_cwd = cwd.join("test.txt");
        assert!(!policy.requires_confirmation("write_file", Some(&path_in_cwd)));
    }

    #[test]
    fn test_trusted_outside_cwd_needs_confirmation() {
        let cwd = std::env::current_dir().unwrap();
        let policy = PermissionPolicy::from_level(PermissionLevel::Trusted, cwd);
        assert!(policy.requires_confirmation("write_file", Some(Path::new("/tmp/outside.txt"))));
    }

    #[test]
    fn test_network_access() {
        let cwd = std::env::current_dir().unwrap();
        let sandboxed = PermissionPolicy::from_level(PermissionLevel::Sandboxed, cwd.clone());
        let trusted = PermissionPolicy::from_level(PermissionLevel::Trusted, cwd);
        assert!(!sandboxed.can_network());
        assert!(trusted.can_network());
    }
}
