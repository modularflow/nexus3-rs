//! MCPSkillAdapter — wraps an MCP tool as a NEXUS3 Skill.
//!
//! Skill name: mcp_{server_name}_{tool_name}

use std::sync::Arc;

use async_trait::async_trait;

use crate::core::types::ToolResult;
use crate::mcp::client::MCPClient;
use crate::mcp::protocol::MCPTool;
use crate::skill::base::Skill;

/// Adapter that exposes an MCP tool as a NEXUS Skill.
pub struct MCPSkillAdapter {
    server_name: String,
    tool: MCPTool,
    client: Arc<MCPClient>,
    prefixed_name: String,
}

impl MCPSkillAdapter {
    pub fn new(server_name: &str, tool: MCPTool, client: Arc<MCPClient>) -> Self {
        let prefixed_name = format!("mcp_{}_{}", server_name, tool.name);
        Self {
            server_name: server_name.to_string(),
            tool,
            client,
            prefixed_name,
        }
    }

    pub fn skill_name(&self) -> &str {
        &self.prefixed_name
    }

    pub fn server_name(&self) -> &str {
        &self.server_name
    }

    pub fn original_tool_name(&self) -> &str {
        &self.tool.name
    }
}

#[async_trait]
impl Skill for MCPSkillAdapter {
    fn name(&self) -> &str {
        &self.prefixed_name
    }

    fn description(&self) -> &str {
        self.tool.description.as_deref().unwrap_or("MCP tool")
    }

    fn parameters(&self) -> serde_json::Value {
        self.tool.input_schema.clone().unwrap_or_else(|| serde_json::json!({
            "type": "object",
            "properties": {}
        }))
    }

    async fn execute(&self, args: serde_json::Value) -> ToolResult {
        if !self.client.is_alive() {
            return ToolResult::err(format!(
                "MCP server '{}' is not connected",
                self.server_name
            ));
        }

        match self.client.call_tool(&self.tool.name, args).await {
            Ok(result) => {
                let text = result.to_text();
                if result.is_error {
                    ToolResult::err(text)
                } else {
                    ToolResult::ok(text)
                }
            }
            Err(e) => ToolResult::err(format!(
                "MCP tool '{}' on server '{}' failed: {}",
                self.tool.name, self.server_name, e
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_skill_name_prefixing() {
        use crate::mcp::transport::McpTransport;
        use crate::mcp::protocol::McpRequest;

        struct DummyTransport;
        #[async_trait]
        impl McpTransport for DummyTransport {
            async fn send(&self, _: &McpRequest) -> anyhow::Result<()> { Ok(()) }
            async fn receive(&self) -> anyhow::Result<crate::mcp::protocol::McpResponse> {
                anyhow::bail!("not implemented")
            }
            async fn close(&self) -> anyhow::Result<()> { Ok(()) }
            fn is_alive(&self) -> bool { false }
        }

        let client = Arc::new(MCPClient::new(Arc::new(DummyTransport)));
        let tool = MCPTool {
            name: "read_file".into(),
            description: Some("Read a file".into()),
            input_schema: None,
        };

        let adapter = MCPSkillAdapter::new("my_server", tool, client);
        assert_eq!(adapter.skill_name(), "mcp_my_server_read_file");
        assert_eq!(adapter.name(), "mcp_my_server_read_file");
        assert_eq!(adapter.description(), "Read a file");
        assert_eq!(adapter.original_tool_name(), "read_file");
    }
}
