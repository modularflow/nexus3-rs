//! OpenAI-compatible provider for OpenRouter, OpenAI, Ollama, vLLM.
//!
//! Implements AsyncProvider via the standard /v1/chat/completions endpoint.
//! Supports non-streaming (complete) and streaming (SSE) responses.

use async_trait::async_trait;
use futures::stream::BoxStream;
use futures::StreamExt;
use reqwest_eventsource::{Event, EventSource};

use crate::config::schema::ProviderConfig;
use crate::core::errors::NexusError;
use crate::core::interfaces::{AsyncProvider, ToolDef};
use crate::core::types::{
    ContentDelta, Message, ReasoningDelta, Role, StreamComplete, StreamEvent, ToolCall,
    ToolCallStarted,
};
use crate::provider::base::BaseProvider;

pub struct OpenAICompatProvider {
    base: BaseProvider,
}

impl OpenAICompatProvider {
    pub fn new(
        config: ProviderConfig,
        model_id: String,
        reasoning: bool,
    ) -> Result<Self, NexusError> {
        let base = BaseProvider::new(config, model_id, reasoning)?;
        Ok(Self { base })
    }

    fn build_endpoint(&self) -> String {
        format!("{}/chat/completions", self.base.base_url())
    }

    fn build_request_body(
        &self,
        messages: &[Message],
        tools: Option<&[ToolDef]>,
        stream: bool,
    ) -> serde_json::Value {
        let openai_messages: Vec<serde_json::Value> = messages
            .iter()
            .map(|msg| message_to_openai(msg))
            .collect();

        let mut body = serde_json::json!({
            "model": self.base.model_id(),
            "messages": openai_messages,
            "stream": stream,
        });

        if let Some(tools) = tools {
            if !tools.is_empty() {
                body["tools"] = serde_json::Value::Array(tools.to_vec());
            }
        }

        body
    }

    fn parse_response(&self, data: &serde_json::Value) -> Result<Message, NexusError> {
        let choice = data
            .get("choices")
            .and_then(|c| c.get(0))
            .ok_or_else(|| NexusError::Provider("No choices in API response".into()))?;

        let message = choice
            .get("message")
            .ok_or_else(|| NexusError::Provider("No message in API response choice".into()))?;

        let role = Role::Assistant;
        let content = message
            .get("content")
            .and_then(|c| c.as_str())
            .unwrap_or("")
            .to_string();

        let mut tool_calls = Vec::new();
        if let Some(tcs) = message.get("tool_calls").and_then(|t| t.as_array()) {
            for tc in tcs {
                let id = tc
                    .get("id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let function = tc.get("function").cloned().unwrap_or_default();
                let name = function
                    .get("name")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let arguments_str = function
                    .get("arguments")
                    .and_then(|v| v.as_str())
                    .unwrap_or("{}");
                let arguments: serde_json::Value =
                    serde_json::from_str(arguments_str).unwrap_or_default();
                tool_calls.push(ToolCall {
                    id,
                    name,
                    arguments,
                });
            }
        }

        Ok(Message {
            role,
            content,
            tool_calls,
            tool_call_id: None,
            meta: Default::default(),
        })
    }
}

#[async_trait]
impl AsyncProvider for OpenAICompatProvider {
    async fn complete(
        &self,
        messages: &[Message],
        tools: Option<&[ToolDef]>,
    ) -> anyhow::Result<Message> {
        let url = self.build_endpoint();
        let body = self.build_request_body(messages, tools, false);
        let data = self.base.make_request(&url, &body).await?;
        Ok(self.parse_response(&data)?)
    }

    fn stream<'a>(
        &'a self,
        messages: &'a [Message],
        tools: Option<&'a [ToolDef]>,
    ) -> BoxStream<'a, anyhow::Result<StreamEvent>> {
        let stream = async_stream::stream! {
            let url = self.build_endpoint();
            let body = self.build_request_body(messages, tools, true);

            let client = match self.base.ensure_client().await {
                Ok(c) => c,
                Err(e) => { yield Err(e.into()); return; }
            };
            let headers = match self.base.build_headers() {
                Ok(h) => h,
                Err(e) => { yield Err(e.into()); return; }
            };

            let request = client
                .post(&url)
                .headers(headers)
                .json(&body);

            let mut es = EventSource::new(request).unwrap();

            let mut accumulated_content = String::new();
            let mut accumulated_tool_calls: Vec<ToolCallAccumulator> = Vec::new();

            loop {
                match es.next().await {
                    Some(Ok(Event::Open)) => {}
                    Some(Ok(Event::Message(msg))) => {
                        if msg.data == "[DONE]" {
                            break;
                        }

                        let data: serde_json::Value = match serde_json::from_str(&msg.data) {
                            Ok(v) => v,
                            Err(e) => {
                                yield Err(anyhow::anyhow!("Failed to parse SSE data: {e}"));
                                continue;
                            }
                        };

                        let delta = match data.get("choices")
                            .and_then(|c| c.get(0))
                            .and_then(|c| c.get("delta"))
                        {
                            Some(d) => d,
                            None => continue,
                        };

                        // Content delta
                        if let Some(text) = delta.get("content").and_then(|c| c.as_str()) {
                            if !text.is_empty() {
                                accumulated_content.push_str(text);
                                yield Ok(StreamEvent::ContentDelta(ContentDelta {
                                    text: text.to_string(),
                                }));
                            }
                        }

                        // Reasoning delta (extended thinking)
                        if let Some(text) = delta.get("reasoning_content").and_then(|c| c.as_str()) {
                            if !text.is_empty() {
                                yield Ok(StreamEvent::ReasoningDelta(ReasoningDelta {
                                    text: text.to_string(),
                                }));
                            }
                        }

                        // Tool call deltas
                        if let Some(tcs) = delta.get("tool_calls").and_then(|t| t.as_array()) {
                            for tc in tcs {
                                let index = tc.get("index").and_then(|i| i.as_u64()).unwrap_or(0) as usize;

                                // Grow accumulator vec as needed
                                while accumulated_tool_calls.len() <= index {
                                    accumulated_tool_calls.push(ToolCallAccumulator::default());
                                }
                                let acc = &mut accumulated_tool_calls[index];

                                if let Some(id) = tc.get("id").and_then(|v| v.as_str()) {
                                    acc.id = id.to_string();
                                }
                                if let Some(function) = tc.get("function") {
                                    if let Some(name) = function.get("name").and_then(|n| n.as_str()) {
                                        acc.name = name.to_string();
                                        yield Ok(StreamEvent::ToolCallStarted(ToolCallStarted {
                                            index,
                                            id: acc.id.clone(),
                                            name: name.to_string(),
                                        }));
                                    }
                                    if let Some(args) = function.get("arguments").and_then(|a| a.as_str()) {
                                        acc.arguments.push_str(args);
                                    }
                                }
                            }
                        }
                    }
                    Some(Err(e)) => {
                        // reqwest-eventsource errors (connection, parse, etc.)
                        yield Err(anyhow::anyhow!("SSE stream error: {e}"));
                        break;
                    }
                    None => break,
                }
            }

            es.close();

            // Build final tool calls
            let tool_calls: Vec<ToolCall> = accumulated_tool_calls
                .into_iter()
                .filter(|acc| !acc.name.is_empty())
                .map(|acc| {
                    let arguments: serde_json::Value =
                        serde_json::from_str(&acc.arguments).unwrap_or_default();
                    ToolCall {
                        id: acc.id,
                        name: acc.name,
                        arguments,
                    }
                })
                .collect();

            let message = Message {
                role: Role::Assistant,
                content: accumulated_content,
                tool_calls,
                tool_call_id: None,
                meta: Default::default(),
            };

            yield Ok(StreamEvent::StreamComplete(StreamComplete { message }));
        };

        Box::pin(stream)
    }
}

/// Accumulator for tool call fragments arriving across SSE chunks.
#[derive(Default)]
struct ToolCallAccumulator {
    id: String,
    name: String,
    arguments: String,
}

/// Convert a Message to OpenAI chat message format.
fn message_to_openai(msg: &Message) -> serde_json::Value {
    let role = match msg.role {
        Role::System => "system",
        Role::User => "user",
        Role::Assistant => "assistant",
        Role::Tool => "tool",
    };

    let mut obj = serde_json::json!({ "role": role });

    if !msg.content.is_empty() {
        obj["content"] = serde_json::Value::String(msg.content.clone());
    }

    if !msg.tool_calls.is_empty() {
        let tc_json: Vec<serde_json::Value> = msg
            .tool_calls
            .iter()
            .map(|tc| {
                serde_json::json!({
                    "id": tc.id,
                    "type": "function",
                    "function": {
                        "name": tc.name,
                        "arguments": tc.arguments.to_string(),
                    }
                })
            })
            .collect();
        obj["tool_calls"] = serde_json::Value::Array(tc_json);
    }

    if let Some(ref tool_call_id) = msg.tool_call_id {
        obj["tool_call_id"] = serde_json::Value::String(tool_call_id.clone());
    }

    obj
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_message_to_openai_user() {
        let msg = Message {
            role: Role::User,
            content: "Hello".into(),
            tool_calls: vec![],
            tool_call_id: None,
            meta: Default::default(),
        };
        let result = message_to_openai(&msg);
        assert_eq!(result["role"], "user");
        assert_eq!(result["content"], "Hello");
    }

    #[test]
    fn test_message_to_openai_assistant_with_tool_calls() {
        let msg = Message {
            role: Role::Assistant,
            content: String::new(),
            tool_calls: vec![ToolCall {
                id: "call_123".into(),
                name: "read_file".into(),
                arguments: serde_json::json!({"path": "/tmp/test.txt"}),
            }],
            tool_call_id: None,
            meta: Default::default(),
        };
        let result = message_to_openai(&msg);
        assert_eq!(result["role"], "assistant");
        let tcs = result["tool_calls"].as_array().unwrap();
        assert_eq!(tcs.len(), 1);
        assert_eq!(tcs[0]["function"]["name"], "read_file");
    }

    #[test]
    fn test_message_to_openai_tool_result() {
        let msg = Message {
            role: Role::Tool,
            content: "file contents here".into(),
            tool_calls: vec![],
            tool_call_id: Some("call_123".into()),
            meta: Default::default(),
        };
        let result = message_to_openai(&msg);
        assert_eq!(result["role"], "tool");
        assert_eq!(result["tool_call_id"], "call_123");
        assert_eq!(result["content"], "file contents here");
    }

    #[test]
    fn test_parse_response() {
        let provider = OpenAICompatProvider {
            base: make_test_base(),
        };

        let data = serde_json::json!({
            "choices": [{
                "message": {
                    "role": "assistant",
                    "content": "Hello there!",
                    "tool_calls": null
                }
            }]
        });

        let msg = provider.parse_response(&data).unwrap();
        assert_eq!(msg.role, Role::Assistant);
        assert_eq!(msg.content, "Hello there!");
        assert!(msg.tool_calls.is_empty());
    }

    #[test]
    fn test_parse_response_with_tool_calls() {
        let provider = OpenAICompatProvider {
            base: make_test_base(),
        };

        let data = serde_json::json!({
            "choices": [{
                "message": {
                    "role": "assistant",
                    "content": null,
                    "tool_calls": [{
                        "id": "call_abc",
                        "type": "function",
                        "function": {
                            "name": "read_file",
                            "arguments": "{\"path\": \"/tmp/foo.txt\"}"
                        }
                    }]
                }
            }]
        });

        let msg = provider.parse_response(&data).unwrap();
        assert_eq!(msg.tool_calls.len(), 1);
        assert_eq!(msg.tool_calls[0].name, "read_file");
        assert_eq!(msg.tool_calls[0].arguments["path"], "/tmp/foo.txt");
    }

    fn make_test_base() -> BaseProvider {
        // Build a BaseProvider that doesn't require a real API key
        use crate::config::schema::{AuthMethod, ProviderConfig, ProviderType};

        let config = ProviderConfig {
            provider_type: ProviderType::Ollama,
            api_key_env: "UNUSED".into(),
            base_url: "http://localhost:11434/v1".into(),
            auth_method: AuthMethod::None,
            extra_headers: Default::default(),
            api_version: None,
            deployment: None,
            models: Default::default(),
            request_timeout: 30.0,
            max_retries: 0,
            retry_backoff: 1.5,
            prompt_caching: false,
            allow_insecure_http: false,
            verify_ssl: true,
            ssl_ca_cert: None,
        };

        BaseProvider::new(config, "llama3.2".into(), false).unwrap()
    }
}
