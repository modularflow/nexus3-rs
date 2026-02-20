//! Service container — dependency injection for skills.
//!
//! Skills receive a ServiceContainer to resolve:
//! - working directory (CWD)
//! - permission level
//! - per-tool allowed paths
//! - per-tool timeouts

use std::collections::HashMap;
use std::path::PathBuf;

use crate::core::permissions::PermissionLevel;

/// Container for services injected into skills.
pub trait ServiceContainer: Send + Sync {
    fn get_cwd(&self) -> PathBuf;
    fn get_permission_level(&self) -> PermissionLevel;
    fn get_tool_allowed_paths(&self, tool_name: &str) -> Option<Vec<PathBuf>>;
    fn get_tool_timeout(&self, tool_name: &str) -> Option<f64>;
    fn is_tool_enabled(&self, tool_name: &str) -> bool;
}

/// Default implementation storing values in-memory.
pub struct DefaultServiceContainer {
    cwd: PathBuf,
    permission_level: PermissionLevel,
    tool_allowed_paths: HashMap<String, Vec<PathBuf>>,
    tool_timeouts: HashMap<String, f64>,
    disabled_tools: Vec<String>,
    #[allow(dead_code)]
    default_timeout: f64,
}

impl DefaultServiceContainer {
    pub fn new(
        cwd: PathBuf,
        permission_level: PermissionLevel,
        default_timeout: f64,
    ) -> Self {
        Self {
            cwd,
            permission_level,
            tool_allowed_paths: HashMap::new(),
            tool_timeouts: HashMap::new(),
            disabled_tools: Vec::new(),
            default_timeout,
        }
    }

    pub fn set_tool_allowed_paths(&mut self, tool: &str, paths: Vec<PathBuf>) {
        self.tool_allowed_paths.insert(tool.to_string(), paths);
    }

    pub fn set_tool_timeout(&mut self, tool: &str, timeout: f64) {
        self.tool_timeouts.insert(tool.to_string(), timeout);
    }

    pub fn disable_tool(&mut self, tool: &str) {
        self.disabled_tools.push(tool.to_string());
    }

    pub fn set_cwd(&mut self, cwd: PathBuf) {
        self.cwd = cwd;
    }
}

impl ServiceContainer for DefaultServiceContainer {
    fn get_cwd(&self) -> PathBuf {
        self.cwd.clone()
    }

    fn get_permission_level(&self) -> PermissionLevel {
        self.permission_level
    }

    fn get_tool_allowed_paths(&self, tool_name: &str) -> Option<Vec<PathBuf>> {
        self.tool_allowed_paths.get(tool_name).cloned()
    }

    fn get_tool_timeout(&self, tool_name: &str) -> Option<f64> {
        self.tool_timeouts.get(tool_name).copied()
    }

    fn is_tool_enabled(&self, tool_name: &str) -> bool {
        !self.disabled_tools.contains(&tool_name.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_default_container() {
        let container = DefaultServiceContainer::new(
            "/tmp".into(),
            PermissionLevel::Trusted,
            30.0,
        );
        assert_eq!(container.get_cwd(), PathBuf::from("/tmp"));
        assert_eq!(container.get_permission_level(), PermissionLevel::Trusted);
        assert!(container.is_tool_enabled("read_file"));
    }

    #[test]
    fn test_disabled_tools() {
        let mut container = DefaultServiceContainer::new(
            "/tmp".into(),
            PermissionLevel::Sandboxed,
            30.0,
        );
        container.disable_tool("write_file");
        assert!(!container.is_tool_enabled("write_file"));
        assert!(container.is_tool_enabled("read_file"));
    }
}
