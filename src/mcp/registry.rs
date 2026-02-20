//! MCP server registry — manages MCP server connections and skill exposure.

use std::collections::HashMap;
use std::sync::Arc;

use tracing::{info, warn};

use crate::config::schema::MCPServerConfig;
use crate::mcp::client::MCPClient;
use crate::mcp::protocol::MCPTool;
use crate::mcp::skill_adapter::MCPSkillAdapter;
use crate::mcp::transport::StdioTransport;

/// A connected MCP server with its client and tools.
pub struct ConnectedServer {
    pub name: String,
    pub client: Arc<MCPClient>,
    pub tools: Vec<MCPTool>,
    pub config: MCPServerConfig,
    pub owner_agent_id: Option<String>,
    pub shared: bool,
}

/// Registry managing multiple MCP server connections.
pub struct MCPServerRegistry {
    servers: HashMap<String, ConnectedServer>,
}

impl MCPServerRegistry {
    pub fn new() -> Self {
        Self {
            servers: HashMap::new(),
        }
    }

    /// Connect to an MCP server using its configuration.
    pub async fn connect(
        &mut self,
        config: &MCPServerConfig,
        owner_agent_id: Option<&str>,
        shared: bool,
    ) -> anyhow::Result<()> {
        let name = &config.name;

        if self.servers.contains_key(name) {
            anyhow::bail!("MCP server '{}' is already connected", name);
        }

        let command = config.get_command_list();
        if command.is_empty() {
            anyhow::bail!("MCP server '{}' has no command configured", name);
        }

        let cwd = config.cwd.as_ref().map(std::path::PathBuf::from);
        let env = config.env.as_ref();

        info!("Connecting to MCP server '{name}'...");

        let transport = StdioTransport::new(
            &command,
            env,
            cwd.as_deref(),
        )
        .await?;

        let transport = Arc::new(transport);
        let client = Arc::new(MCPClient::new(transport));

        // Initialize the connection
        client.connect().await.map_err(|e| {
            anyhow::anyhow!("Failed to initialize MCP server '{}': {}", name, e)
        })?;

        // List tools (graceful — don't fail if tool listing fails)
        let tools = match client.list_tools().await {
            Ok(tools) => {
                info!("MCP server '{}': {} tools available", name, tools.len());
                tools
            }
            Err(e) => {
                warn!("MCP server '{}': tool listing failed ({}), connecting with empty tools", name, e);
                Vec::new()
            }
        };

        self.servers.insert(
            name.clone(),
            ConnectedServer {
                name: name.clone(),
                client,
                tools,
                config: config.clone(),
                owner_agent_id: owner_agent_id.map(String::from),
                shared,
            },
        );

        Ok(())
    }

    /// Disconnect from an MCP server.
    pub async fn disconnect(&mut self, name: &str) -> anyhow::Result<()> {
        if let Some(server) = self.servers.remove(name) {
            let _ = server.client.close().await;
            info!("Disconnected from MCP server '{name}'");
            Ok(())
        } else {
            anyhow::bail!("MCP server '{}' is not connected", name)
        }
    }

    /// Get all MCP skill adapters visible to a specific agent.
    pub fn get_all_skills(&self, agent_id: Option<&str>) -> Vec<Arc<MCPSkillAdapter>> {
        let mut skills = Vec::new();

        for server in self.servers.values() {
            // Visibility: shared servers visible to all, private only to owner
            let visible = server.shared
                || server.owner_agent_id.is_none()
                || server.owner_agent_id.as_deref() == agent_id;

            if !visible {
                continue;
            }

            for tool in &server.tools {
                skills.push(Arc::new(MCPSkillAdapter::new(
                    &server.name,
                    tool.clone(),
                    Arc::clone(&server.client),
                )));
            }
        }

        skills
    }

    /// List connected server names.
    pub fn list_servers(&self) -> Vec<String> {
        self.servers.keys().cloned().collect()
    }

    /// Check if a server is connected.
    pub fn is_connected(&self, name: &str) -> bool {
        self.servers.contains_key(name)
    }

    /// Get server info for a connected server.
    pub fn get_server(&self, name: &str) -> Option<&ConnectedServer> {
        self.servers.get(name)
    }

    /// Retry tool listing for a server (after fixing configuration).
    pub async fn retry_tools(&mut self, name: &str) -> anyhow::Result<usize> {
        let server = self.servers.get_mut(name)
            .ok_or_else(|| anyhow::anyhow!("MCP server '{}' is not connected", name))?;

        let tools = server.client.list_tools().await?;
        let count = tools.len();
        server.tools = tools;
        Ok(count)
    }

    /// Close all connections.
    pub async fn close_all(&mut self) {
        let names: Vec<String> = self.servers.keys().cloned().collect();
        for name in names {
            if let Some(server) = self.servers.remove(&name) {
                let _ = server.client.close().await;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_registry_new() {
        let registry = MCPServerRegistry::new();
        assert!(registry.list_servers().is_empty());
    }

    #[test]
    fn test_registry_not_connected() {
        let registry = MCPServerRegistry::new();
        assert!(!registry.is_connected("nonexistent"));
    }

    #[test]
    fn test_get_all_skills_empty() {
        let registry = MCPServerRegistry::new();
        let skills = registry.get_all_skills(Some("agent1"));
        assert!(skills.is_empty());
    }
}
