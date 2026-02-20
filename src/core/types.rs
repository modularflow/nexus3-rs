//! Core data types for NEXUS3.
//!
//! Message, ToolCall, ToolResult, Role - used in session, provider, skills.
//! StreamEvent variants - yielded by provider.stream() for content/tool/completion.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Message role in a conversation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    System,
    User,
    Assistant,
    Tool,
}

/// A request to execute a tool.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub arguments: serde_json::Value,
}

/// A message in a conversation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Message {
    pub role: Role,
    pub content: String,
    #[serde(default)]
    pub tool_calls: Vec<ToolCall>,
    #[serde(default)]
    pub tool_call_id: Option<String>,
    #[serde(default)]
    pub meta: HashMap<String, serde_json::Value>,
}

impl Message {
    pub fn assistant(content: &str) -> Self {
        Self {
            role: Role::Assistant,
            content: content.to_string(),
            tool_calls: Vec::new(),
            tool_call_id: None,
            meta: Default::default(),
        }
    }

    pub fn user(content: &str) -> Self {
        Self {
            role: Role::User,
            content: content.to_string(),
            tool_calls: Vec::new(),
            tool_call_id: None,
            meta: Default::default(),
        }
    }

    pub fn system(content: &str) -> Self {
        Self {
            role: Role::System,
            content: content.to_string(),
            tool_calls: Vec::new(),
            tool_call_id: None,
            meta: Default::default(),
        }
    }
}

/// Result of executing a tool.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ToolResult {
    #[serde(default)]
    pub output: String,
    #[serde(default)]
    pub error: String,
}

impl ToolResult {
    /// Returns true if the tool execution succeeded (no error).
    pub fn success(&self) -> bool {
        self.error.is_empty()
    }
}

// --- Streaming Types ---

/// Chunk of content text from the stream.
#[derive(Debug, Clone, PartialEq)]
pub struct ContentDelta {
    pub text: String,
}

/// Chunk of reasoning/thinking content.
#[derive(Debug, Clone, PartialEq)]
pub struct ReasoningDelta {
    pub text: String,
}

/// Notification that a tool call has been detected in the stream.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolCallStarted {
    pub index: usize,
    pub id: String,
    pub name: String,
}

/// Stream ended; final accumulated message.
#[derive(Debug, Clone, PartialEq)]
pub struct StreamComplete {
    pub message: Message,
}

/// Events yielded by provider.stream().
#[derive(Debug, Clone, PartialEq)]
pub enum StreamEvent {
    ContentDelta(ContentDelta),
    ReasoningDelta(ReasoningDelta),
    ToolCallStarted(ToolCallStarted),
    StreamComplete(StreamComplete),
}
