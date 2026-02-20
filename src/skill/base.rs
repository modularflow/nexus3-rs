//! Skill protocol and base implementations.
//!
//! Skill trait: name, description, parameters (JSON Schema), execute(args) -> ToolResult
//! SkillFactory: closure that creates skills from a ServiceContainer.

use async_trait::async_trait;
use std::sync::Arc;

use crate::core::types::ToolResult;
use crate::skill::services::ServiceContainer;

/// Skill protocol — tools that agents invoke.
#[async_trait]
pub trait Skill: Send + Sync {
    fn name(&self) -> &str;
    fn description(&self) -> &str;
    /// JSON Schema for parameters (OpenAI function format).
    fn parameters(&self) -> serde_json::Value;
    /// Execute the skill with the given arguments.
    async fn execute(&self, args: serde_json::Value) -> ToolResult;
}

/// Factory: `(ServiceContainer) -> Arc<dyn Skill>`.
pub type SkillFactory = Box<
    dyn Fn(Arc<dyn ServiceContainer>) -> Arc<dyn Skill> + Send + Sync,
>;

impl ToolResult {
    /// Create a successful ToolResult.
    pub fn ok(output: impl Into<String>) -> Self {
        Self {
            output: output.into(),
            error: String::new(),
        }
    }

    /// Create an error ToolResult.
    pub fn err(error: impl Into<String>) -> Self {
        Self {
            output: String::new(),
            error: error.into(),
        }
    }
}
