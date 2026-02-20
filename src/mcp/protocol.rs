//! MCP protocol types — JSON-RPC 2.0 for Model Context Protocol.

use serde::{Deserialize, Serialize};

/// MCP protocol version.
pub const MCP_PROTOCOL_VERSION: &str = "2025-11-25";

/// Maximum output size from MCP tools.
pub const MAX_MCP_OUTPUT_SIZE: usize = 10 * 1024 * 1024;

// ── Protocol messages ──────────────────────────────────────────────────────

/// JSON-RPC request.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpRequest {
    pub jsonrpc: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<serde_json::Value>,
    pub method: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub params: Option<serde_json::Value>,
}

impl McpRequest {
    pub fn new(id: u64, method: &str, params: serde_json::Value) -> Self {
        Self {
            jsonrpc: "2.0".into(),
            id: Some(serde_json::Value::Number(id.into())),
            method: method.into(),
            params: Some(params),
        }
    }

    /// Notification (no id, no response expected).
    pub fn notification(method: &str) -> Self {
        Self {
            jsonrpc: "2.0".into(),
            id: None,
            method: method.into(),
            params: None,
        }
    }
}

/// JSON-RPC response.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpResponse {
    pub jsonrpc: String,
    pub id: Option<serde_json::Value>,
    pub result: Option<serde_json::Value>,
    pub error: Option<McpRpcError>,
}

/// JSON-RPC error object.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpRpcError {
    pub code: i32,
    pub message: String,
    pub data: Option<serde_json::Value>,
}

// ── MCP types ──────────────────────────────────────────────────────────────

/// An MCP tool definition.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MCPTool {
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default, rename = "inputSchema")]
    pub input_schema: Option<serde_json::Value>,
}

/// An MCP resource definition.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MCPResource {
    pub uri: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default, rename = "mimeType")]
    pub mime_type: Option<String>,
}

/// Content block in a tool result.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MCPContent {
    #[serde(rename = "type")]
    pub content_type: String,
    #[serde(default)]
    pub text: Option<String>,
}

/// Result from calling an MCP tool.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MCPToolResult {
    #[serde(default)]
    pub content: Vec<MCPContent>,
    #[serde(default, rename = "isError")]
    pub is_error: bool,
}

impl MCPToolResult {
    /// Concatenate all text content blocks.
    pub fn to_text(&self) -> String {
        let text: String = self
            .content
            .iter()
            .filter_map(|c| c.text.as_deref())
            .collect::<Vec<_>>()
            .join("");

        if text.len() > MAX_MCP_OUTPUT_SIZE {
            format!(
                "{}...\n(output truncated at {} bytes)",
                &text[..MAX_MCP_OUTPUT_SIZE],
                MAX_MCP_OUTPUT_SIZE
            )
        } else {
            text
        }
    }
}

/// Server info returned from initialize.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MCPServerInfo {
    pub name: String,
    #[serde(default)]
    pub version: Option<String>,
}

/// Server capabilities returned from initialize.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MCPCapabilities {
    #[serde(default)]
    pub tools: Option<serde_json::Value>,
    #[serde(default)]
    pub resources: Option<serde_json::Value>,
    #[serde(default)]
    pub prompts: Option<serde_json::Value>,
}

/// Initialize result from server.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MCPInitializeResult {
    #[serde(default, rename = "serverInfo")]
    pub server_info: Option<MCPServerInfo>,
    #[serde(default)]
    pub capabilities: MCPCapabilities,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_mcp_request_serialization() {
        let req = McpRequest::new(1, "tools/list", serde_json::json!({}));
        let json = serde_json::to_string(&req).unwrap();
        assert!(json.contains("tools/list"));
        assert!(json.contains("\"id\":1"));
    }

    #[test]
    fn test_mcp_notification() {
        let notif = McpRequest::notification("notifications/initialized");
        let json = serde_json::to_string(&notif).unwrap();
        assert!(!json.contains("\"id\""));
    }

    #[test]
    fn test_mcp_tool_result_to_text() {
        let result = MCPToolResult {
            content: vec![
                MCPContent { content_type: "text".into(), text: Some("hello ".into()) },
                MCPContent { content_type: "text".into(), text: Some("world".into()) },
            ],
            is_error: false,
        };
        assert_eq!(result.to_text(), "hello world");
    }

    #[test]
    fn test_mcp_response_parse() {
        let json = r#"{"jsonrpc":"2.0","id":1,"result":{"tools":[]}}"#;
        let resp: McpResponse = serde_json::from_str(json).unwrap();
        assert!(resp.error.is_none());
        assert!(resp.result.is_some());
    }
}
