//! Model Context Protocol client — connect to MCP servers, expose tools as skills.
//!
//! Protocol: JSON-RPC 2.0 with MCP extensions (initialize, tools/list, tools/call).
//! Transport: stdio (spawn child process) or HTTP.
//! Client: connect, list_tools, call_tool, list_resources, close.
//! Adapter: MCPSkillAdapter wraps MCPTool as NEXUS3 Skill.
//! Registry: MCPServerRegistry manages multiple server connections.

pub mod client;
pub mod protocol;
pub mod registry;
pub mod skill_adapter;
pub mod transport;

pub use client::MCPClient;
pub use protocol::{MCPTool, MCPToolResult, MCPContent, MCPServerInfo, MCPResource};
pub use registry::MCPServerRegistry;
pub use skill_adapter::MCPSkillAdapter;
pub use transport::{McpTransport, StdioTransport};
