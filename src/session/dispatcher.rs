//! Tool dispatcher — executes skills via registry.
//!
//! execute_tool(name, args) -> get skill from registry -> execute(args) -> ToolResult.

use std::sync::Arc;
use tokio::sync::Mutex;

use crate::core::types::ToolResult;
use crate::skill::registry::SkillRegistry;

/// Dispatches tool calls to skills. Validates parameters before execution.
#[derive(Clone)]
pub struct ToolDispatcher {
    registry: Arc<Mutex<SkillRegistry>>,
}

impl ToolDispatcher {
    pub fn new(registry: Arc<Mutex<SkillRegistry>>) -> Self {
        Self { registry }
    }

    /// Execute a tool by name with parsed arguments.
    pub async fn execute_tool(
        &self,
        name: &str,
        args: serde_json::Value,
    ) -> ToolResult {
        let skill = {
            let mut registry = self.registry.lock().await;
            registry.get(name)
        };

        match skill {
            Some(skill) => skill.execute(args).await,
            None => ToolResult::err(format!("Unknown tool: {name}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::permissions::PermissionLevel;
    use crate::skill::services::DefaultServiceContainer;
    use crate::skill::ServiceContainer;

    #[tokio::test]
    async fn test_dispatch_unknown_tool() {
        let container = DefaultServiceContainer::new(
            "/tmp".into(),
            PermissionLevel::Trusted,
            30.0,
        );
        let services: Arc<dyn ServiceContainer> = Arc::new(container);
        let registry = SkillRegistry::new(services);
        let dispatcher = ToolDispatcher::new(Arc::new(Mutex::new(registry)));

        let result = dispatcher
            .execute_tool("nonexistent", serde_json::json!({}))
            .await;
        assert!(!result.success());
        assert!(result.error.contains("Unknown tool"));
    }
}
