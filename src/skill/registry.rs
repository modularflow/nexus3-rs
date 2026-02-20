//! Skill registry — register and lookup skills.
//!
//! register(name, factory) — register a skill factory.
//! `get(name)` -> `Option<Arc<dyn Skill>>` — lazy instantiation.
//! get_definitions() -> OpenAI function format for API.
//! get_definitions_filtered(disabled) — filter out disabled tools.

use std::collections::HashMap;
use std::sync::Arc;

use crate::skill::base::{Skill, SkillFactory};
use crate::skill::services::ServiceContainer;

/// Skill specification for registration.
pub struct SkillSpec {
    pub name: String,
    pub description: String,
    pub parameters: serde_json::Value,
    pub factory: SkillFactory,
}

/// Registry of skills. Lazy instantiation via factory.
pub struct SkillRegistry {
    specs: HashMap<String, SkillSpec>,
    instances: HashMap<String, Arc<dyn Skill>>,
    services: Arc<dyn ServiceContainer>,
}

impl SkillRegistry {
    pub fn new(services: Arc<dyn ServiceContainer>) -> Self {
        Self {
            specs: HashMap::new(),
            instances: HashMap::new(),
            services,
        }
    }

    /// Register a skill factory with metadata.
    pub fn register(
        &mut self,
        name: &str,
        factory: SkillFactory,
        description: &str,
        parameters: serde_json::Value,
    ) {
        self.specs.insert(
            name.to_string(),
            SkillSpec {
                name: name.to_string(),
                description: description.to_string(),
                parameters,
                factory,
            },
        );
    }

    /// Get skill instance. Creates via factory if not cached.
    pub fn get(&mut self, name: &str) -> Option<Arc<dyn Skill>> {
        if let Some(skill) = self.instances.get(name) {
            return Some(Arc::clone(skill));
        }
        let spec = self.specs.get(name)?;
        let skill = (spec.factory)(Arc::clone(&self.services));
        self.instances.insert(name.to_string(), Arc::clone(&skill));
        Some(skill)
    }

    /// Get OpenAI-format tool definitions for API.
    pub fn get_definitions(&self) -> Vec<serde_json::Value> {
        self.specs
            .values()
            .map(|s| {
                serde_json::json!({
                    "type": "function",
                    "function": {
                        "name": s.name,
                        "description": s.description,
                        "parameters": s.parameters
                    }
                })
            })
            .collect()
    }

    /// Get tool definitions, filtering out disabled tools.
    pub fn get_definitions_filtered(&self, disabled_tools: &[String]) -> Vec<serde_json::Value> {
        self.specs
            .values()
            .filter(|s| !disabled_tools.contains(&s.name))
            .map(|s| {
                serde_json::json!({
                    "type": "function",
                    "function": {
                        "name": s.name,
                        "description": s.description,
                        "parameters": s.parameters
                    }
                })
            })
            .collect()
    }

    /// List all registered skill names.
    pub fn list_skills(&self) -> Vec<String> {
        self.specs.keys().cloned().collect()
    }

    /// Check if a skill is registered.
    pub fn has_skill(&self, name: &str) -> bool {
        self.specs.contains_key(name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::permissions::PermissionLevel;
    use crate::skill::services::DefaultServiceContainer;
    use crate::core::types::ToolResult;

    fn make_registry() -> SkillRegistry {
        let container = DefaultServiceContainer::new(
            "/tmp".into(),
            PermissionLevel::Trusted,
            30.0,
        );
        let services: Arc<dyn ServiceContainer> = Arc::new(container);
        let mut registry = SkillRegistry::new(services);

        // Register a test skill
        registry.register(
            "test_skill",
            Box::new(|_svc| {
                Arc::new(TestSkill)
            }),
            "A test skill",
            serde_json::json!({
                "type": "object",
                "properties": {},
            }),
        );

        registry
    }

    struct TestSkill;

    #[async_trait::async_trait]
    impl Skill for TestSkill {
        fn name(&self) -> &str { "test_skill" }
        fn description(&self) -> &str { "A test skill" }
        fn parameters(&self) -> serde_json::Value {
            serde_json::json!({})
        }
        async fn execute(&self, _args: serde_json::Value) -> ToolResult {
            ToolResult::ok("test output")
        }
    }

    #[test]
    fn test_register_and_get() {
        let mut registry = make_registry();
        let skill = registry.get("test_skill");
        assert!(skill.is_some());
        assert_eq!(skill.unwrap().name(), "test_skill");
    }

    #[test]
    fn test_get_unknown() {
        let mut registry = make_registry();
        assert!(registry.get("nonexistent").is_none());
    }

    #[test]
    fn test_get_definitions() {
        let registry = make_registry();
        let defs = registry.get_definitions();
        assert_eq!(defs.len(), 1);
        assert_eq!(defs[0]["function"]["name"], "test_skill");
    }

    #[test]
    fn test_get_definitions_filtered() {
        let registry = make_registry();
        let defs = registry.get_definitions_filtered(&["test_skill".into()]);
        assert!(defs.is_empty());
    }
}
