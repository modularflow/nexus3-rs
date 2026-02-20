//! Provider and callback interfaces.
//!
//! AsyncProvider - LLM completion/streaming protocol.
//! RawLogCallback - optional raw API logging (debug).

use async_trait::async_trait;
use futures::stream::BoxStream;

use crate::core::types::{Message, StreamEvent};

/// JSON Schema format for tool definitions (OpenAI function format).
pub type ToolDef = serde_json::Value;

/// LLM provider protocol - supports completion and streaming.
#[async_trait]
pub trait AsyncProvider: Send + Sync {
    /// Non-streaming completion. Returns final message.
    async fn complete(
        &self,
        messages: &[Message],
        tools: Option<&[ToolDef]>,
    ) -> anyhow::Result<Message>;

    /// Streaming completion. Yields StreamEvents for content, tool calls, completion.
    fn stream<'a>(
        &'a self,
        messages: &'a [Message],
        tools: Option<&'a [ToolDef]>,
    ) -> BoxStream<'a, anyhow::Result<StreamEvent>>;
}

/// Callback for raw API request/response logging (debug mode).
pub trait RawLogCallback: Send + Sync {
    fn on_request(&self, _endpoint: &str, _payload: &str) {}
    fn on_response(&self, _status: u16, _body: &str) {}
    fn on_chunk(&self, _chunk: &str) {}
    fn on_stream_complete(&self, _summary: &str) {}
}
