//! MCP client — connect to MCP servers, list tools, call tools.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use crate::mcp::protocol::*;
use crate::mcp::transport::McpTransport;

/// MCP client. Connects to an MCP server via a transport (stdio or HTTP).
pub struct MCPClient {
    transport: Arc<dyn McpTransport>,
    next_id: AtomicU64,
    server_info: tokio::sync::Mutex<Option<MCPServerInfo>>,
    capabilities: tokio::sync::Mutex<MCPCapabilities>,
    tools: tokio::sync::Mutex<Vec<MCPTool>>,
}

impl MCPClient {
    pub fn new(transport: Arc<dyn McpTransport>) -> Self {
        Self {
            transport,
            next_id: AtomicU64::new(1),
            server_info: tokio::sync::Mutex::new(None),
            capabilities: tokio::sync::Mutex::new(MCPCapabilities::default()),
            tools: tokio::sync::Mutex::new(Vec::new()),
        }
    }

    fn next_request_id(&self) -> u64 {
        self.next_id.fetch_add(1, Ordering::Relaxed)
    }

    /// Send a request and wait for response.
    async fn request(&self, method: &str, params: serde_json::Value) -> anyhow::Result<serde_json::Value> {
        let id = self.next_request_id();
        let request = McpRequest::new(id, method, params);

        self.transport.send(&request).await?;
        let response = self.transport.receive().await?;

        // Verify response ID matches
        if let Some(ref resp_id) = response.id {
            let expected = serde_json::Value::Number(id.into());
            if resp_id != &expected {
                anyhow::bail!("MCP response ID mismatch: expected {id}, got {resp_id}");
            }
        }

        if let Some(error) = response.error {
            anyhow::bail!("MCP error ({}): {}", error.code, error.message);
        }

        Ok(response.result.unwrap_or(serde_json::Value::Null))
    }

    /// Send a notification (no response expected).
    async fn notify(&self, method: &str) -> anyhow::Result<()> {
        let notif = McpRequest::notification(method);
        self.transport.send(&notif).await
    }

    /// Connect and initialize the MCP server.
    pub async fn connect(&self) -> anyhow::Result<()> {
        let result = self.request("initialize", serde_json::json!({
            "protocolVersion": MCP_PROTOCOL_VERSION,
            "capabilities": {},
            "clientInfo": {
                "name": "nexus3",
                "version": env!("CARGO_PKG_VERSION")
            }
        })).await?;

        let init_result: MCPInitializeResult = serde_json::from_value(result)?;

        *self.server_info.lock().await = init_result.server_info;
        *self.capabilities.lock().await = init_result.capabilities;

        // Send initialized notification
        self.notify("notifications/initialized").await?;

        Ok(())
    }

    /// List available tools from the server (with pagination).
    pub async fn list_tools(&self) -> anyhow::Result<Vec<MCPTool>> {
        let mut all_tools = Vec::new();
        let mut cursor: Option<String> = None;

        loop {
            let params = match &cursor {
                Some(c) => serde_json::json!({"cursor": c}),
                None => serde_json::json!({}),
            };

            let result = self.request("tools/list", params).await?;

            let tools_array = result.get("tools")
                .and_then(|t| t.as_array())
                .cloned()
                .unwrap_or_default();

            for tool_val in tools_array {
                if let Ok(tool) = serde_json::from_value::<MCPTool>(tool_val) {
                    all_tools.push(tool);
                }
            }

            // Check for pagination cursor
            cursor = result.get("nextCursor")
                .and_then(|c| c.as_str())
                .map(String::from);

            if cursor.is_none() {
                break;
            }
        }

        *self.tools.lock().await = all_tools.clone();
        Ok(all_tools)
    }

    /// Call a tool on the server.
    pub async fn call_tool(&self, name: &str, arguments: serde_json::Value) -> anyhow::Result<MCPToolResult> {
        let result = self.request("tools/call", serde_json::json!({
            "name": name,
            "arguments": arguments
        })).await?;

        let tool_result: MCPToolResult = serde_json::from_value(result)?;
        Ok(tool_result)
    }

    /// List available resources from the server.
    pub async fn list_resources(&self) -> anyhow::Result<Vec<MCPResource>> {
        let result = self.request("resources/list", serde_json::json!({})).await?;

        let resources = result.get("resources")
            .and_then(|r| r.as_array())
            .cloned()
            .unwrap_or_default();

        let mut parsed = Vec::new();
        for r in resources {
            if let Ok(resource) = serde_json::from_value::<MCPResource>(r) {
                parsed.push(resource);
            }
        }

        Ok(parsed)
    }

    /// Get the server info (after connect).
    pub async fn server_info(&self) -> Option<MCPServerInfo> {
        self.server_info.lock().await.clone()
    }

    /// Get cached tools list.
    pub async fn cached_tools(&self) -> Vec<MCPTool> {
        self.tools.lock().await.clone()
    }

    /// Check if the transport is still alive.
    pub fn is_alive(&self) -> bool {
        self.transport.is_alive()
    }

    /// Close the connection.
    pub async fn close(&self) -> anyhow::Result<()> {
        self.transport.close().await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_client_creation() {
        // Just verify the struct can be created with a mock transport
        struct MockTransport;

        #[async_trait::async_trait]
        impl McpTransport for MockTransport {
            async fn send(&self, _: &McpRequest) -> anyhow::Result<()> { Ok(()) }
            async fn receive(&self) -> anyhow::Result<McpResponse> {
                Ok(McpResponse {
                    jsonrpc: "2.0".into(),
                    id: Some(serde_json::json!(1)),
                    result: Some(serde_json::json!({})),
                    error: None,
                })
            }
            async fn close(&self) -> anyhow::Result<()> { Ok(()) }
            fn is_alive(&self) -> bool { true }
        }

        let transport = Arc::new(MockTransport);
        let client = MCPClient::new(transport);
        assert!(client.is_alive());
    }
}
