//! Chat session coordinator.
//!
//! Session orchestrates: provider.stream() -> StreamEvent handling ->
//! tool execution via ToolDispatcher -> append tool results -> loop.

use std::sync::Arc;

use async_trait::async_trait;
use futures::StreamExt;
use tokio::sync::Semaphore;

use crate::config::schema::CompactionConfig;
use crate::context::compaction::{
    build_summarize_prompt, create_summary_message, select_messages_for_compaction,
};
use crate::context::manager::ContextManager;
use crate::core::interfaces::AsyncProvider;
use crate::core::policy::{ConfirmationResult, PermissionPolicy};
use crate::core::types::{Message, Role, StreamEvent, ToolResult};
use crate::session::dispatcher::ToolDispatcher;

/// Result of Session::send().
pub struct SendResult {
    pub content: String,
    pub tool_calls_made: usize,
    pub halted_at_iteration_limit: bool,
}

/// Callback for streaming events.
pub trait SessionCallback: Send + Sync {
    fn on_content(&self, _text: &str) {}
    fn on_reasoning(&self, _text: &str) {}
    fn on_tool_started(&self, _name: &str) {}
    fn on_tool_complete(&self, _name: &str, _result: &ToolResult) {}
    fn on_stream_complete(&self) {}
}

/// No-op callback for non-interactive usage.
pub struct NoopCallback;
impl SessionCallback for NoopCallback {}

/// Callback for permission confirmation in TRUSTED mode.
/// Called before executing destructive tools.
#[async_trait]
pub trait ConfirmCallback: Send + Sync {
    async fn confirm(
        &self,
        tool_name: &str,
        args: &serde_json::Value,
        path_hint: Option<&str>,
    ) -> ConfirmationResult;
}

/// Auto-allow callback (for YOLO mode or non-interactive).
pub struct AutoAllowCallback;

#[async_trait]
impl ConfirmCallback for AutoAllowCallback {
    async fn confirm(
        &self,
        _tool_name: &str,
        _args: &serde_json::Value,
        _path_hint: Option<&str>,
    ) -> ConfirmationResult {
        ConfirmationResult::AllowOnce
    }
}

/// Session coordinator — connects provider, context, and tool dispatcher.
pub struct Session {
    provider: Arc<dyn AsyncProvider>,
    pub context: ContextManager,
    dispatcher: ToolDispatcher,
    max_iterations: u32,
    max_concurrent_tools: usize,
    compaction_config: CompactionConfig,
    policy: Option<PermissionPolicy>,
    confirm_callback: Option<Arc<dyn ConfirmCallback>>,
}

impl Session {
    pub fn new(
        provider: Arc<dyn AsyncProvider>,
        context: ContextManager,
        dispatcher: ToolDispatcher,
        max_iterations: u32,
    ) -> Self {
        Self {
            provider,
            context,
            dispatcher,
            max_iterations,
            max_concurrent_tools: 10,
            compaction_config: CompactionConfig::default(),
            policy: None,
            confirm_callback: None,
        }
    }

    pub fn with_max_concurrent_tools(mut self, max: usize) -> Self {
        self.max_concurrent_tools = max;
        self
    }

    pub fn with_compaction_config(mut self, config: CompactionConfig) -> Self {
        self.compaction_config = config;
        self
    }

    pub fn with_policy(mut self, policy: PermissionPolicy) -> Self {
        self.policy = Some(policy);
        self
    }

    pub fn with_confirm_callback(mut self, cb: Arc<dyn ConfirmCallback>) -> Self {
        self.confirm_callback = Some(cb);
        self
    }

    /// Swap the provider (used for /model switching).
    pub fn set_provider(&mut self, provider: Arc<dyn AsyncProvider>) {
        self.provider = provider;
    }

    /// Check if compaction should trigger based on usage ratio.
    async fn should_compact(&mut self) -> bool {
        if !self.compaction_config.enabled {
            return false;
        }
        self.context.usage_ratio().await >= self.compaction_config.trigger_threshold
    }

    /// Run compaction: summarize old messages, preserve recent ones.
    /// Uses the session's provider for summarization (or a dedicated compaction model
    /// if configured — currently falls back to the main provider).
    pub async fn compact(&mut self) -> anyhow::Result<String> {
        let available = self.context.context_window as usize;
        let selection = select_messages_for_compaction(
            &self.context.messages,
            available,
            self.compaction_config.recent_preserve_ratio,
        );

        if selection.to_summarize.is_empty() {
            return Ok("Nothing to compact — no old messages to summarize.".into());
        }

        let summary_budget = (available as f64 * self.compaction_config.summary_budget_ratio) as usize;
        let prompt = build_summarize_prompt(&selection.to_summarize, summary_budget);
        let summarize_count = selection.to_summarize.len();
        let preserve_count = selection.to_preserve.len();

        let summary_messages = vec![Message {
            role: Role::User,
            content: prompt,
            tool_calls: Vec::new(),
            tool_call_id: None,
            meta: Default::default(),
        }];

        let response = self.provider.complete(&summary_messages, None).await?;
        let summary_msg = create_summary_message(&response.content);

        let mut new_messages = vec![summary_msg];
        new_messages.extend(selection.to_preserve);
        self.context.replace_messages(new_messages);

        self.context.invalidate_prompt_cache();

        Ok(format!(
            "Compacted: summarized {summarize_count} messages, preserved {preserve_count} recent"
        ))
    }

    /// Send user content, run turn loop until no tool calls or limit reached.
    pub async fn send(
        &mut self,
        content: &str,
        tools: &[serde_json::Value],
        callback: &dyn SessionCallback,
    ) -> anyhow::Result<SendResult> {
        // Append user message
        self.context.append(Message {
            role: Role::User,
            content: content.to_string(),
            tool_calls: Vec::new(),
            tool_call_id: None,
            meta: Default::default(),
        });

        let mut total_tool_calls = 0usize;
        let mut final_content = String::new();

        for _iteration in 0..self.max_iterations {
            let messages = self.context.get_messages_for_api().await;
            let tool_defs: Option<&[serde_json::Value]> = if tools.is_empty() {
                None
            } else {
                Some(tools)
            };

            // Stream response (scoped to drop stream before we mutate self)
            let msg = {
                let mut stream = self.provider.stream(&messages, tool_defs);
                let mut assistant_message: Option<Message> = None;

                while let Some(event) = stream.next().await {
                    match event? {
                        StreamEvent::ContentDelta(delta) => {
                            callback.on_content(&delta.text);
                        }
                        StreamEvent::ReasoningDelta(delta) => {
                            callback.on_reasoning(&delta.text);
                        }
                        StreamEvent::ToolCallStarted(started) => {
                            callback.on_tool_started(&started.name);
                        }
                        StreamEvent::StreamComplete(complete) => {
                            callback.on_stream_complete();
                            assistant_message = Some(complete.message);
                        }
                    }
                }

                match assistant_message {
                    Some(m) => m,
                    None => {
                        return Err(anyhow::anyhow!("Stream ended without StreamComplete"));
                    }
                }
            };

            final_content = msg.content.clone();
            let tool_calls = msg.tool_calls.clone();

            // Append assistant message
            self.context.append(msg);

            // If no tool calls, we're done
            if tool_calls.is_empty() {
                // Auto-compact if threshold exceeded
                if self.should_compact().await {
                    let _ = self.compact().await;
                }

                return Ok(SendResult {
                    content: final_content,
                    tool_calls_made: total_tool_calls,
                    halted_at_iteration_limit: false,
                });
            }

            // Execute tool calls in parallel (bounded by semaphore)
            // First, check confirmation for TRUSTED mode if policy is set.
            let mut approved_calls = Vec::with_capacity(tool_calls.len());

            for tc in &tool_calls {
                if let Some(ref policy) = self.policy {
                    let path_str = tc.arguments.get("path").and_then(|v| v.as_str());
                    let path = path_str.map(std::path::Path::new);

                    if policy.requires_confirmation(&tc.name, path) {
                        if let Some(ref cb) = self.confirm_callback {
                            let result = cb.confirm(&tc.name, &tc.arguments, path_str).await;
                            if result == ConfirmationResult::Deny {
                                callback.on_tool_complete(
                                    &tc.name,
                                    &ToolResult::err("Denied by user"),
                                );
                                self.context.append(Message {
                                    role: Role::Tool,
                                    content: "Error: Permission denied by user".into(),
                                    tool_calls: Vec::new(),
                                    tool_call_id: Some(tc.id.clone()),
                                    meta: Default::default(),
                                });
                                continue;
                            }
                        }
                    }
                }
                approved_calls.push(tc);
            }

            total_tool_calls += approved_calls.len();
            let semaphore = Arc::new(Semaphore::new(self.max_concurrent_tools));
            let mut handles = Vec::with_capacity(approved_calls.len());

            for tc in &approved_calls {
                let sem = semaphore.clone();
                let dispatcher = self.dispatcher.clone();
                let name = tc.name.clone();
                let args = tc.arguments.clone();
                let id = tc.id.clone();

                handles.push(tokio::spawn(async move {
                    let _permit = sem.acquire().await.unwrap();
                    let result = dispatcher.execute_tool(&name, args).await;
                    (id, name, result)
                }));
            }

            for handle in handles {
                let (id, name, result) = handle.await.unwrap_or_else(|e| {
                    (String::new(), String::new(), ToolResult::err(format!("Task panicked: {e}")))
                });
                callback.on_tool_complete(&name, &result);

                let tool_content = if result.success() {
                    result.output
                } else {
                    format!("Error: {}", result.error)
                };

                self.context.append(Message {
                    role: Role::Tool,
                    content: tool_content,
                    tool_calls: Vec::new(),
                    tool_call_id: Some(id),
                    meta: Default::default(),
                });
            }

            // Tools may have changed git state or files — invalidate prompt cache
            self.context.invalidate_prompt_cache();
        }

        // Hit iteration limit
        Ok(SendResult {
            content: final_content,
            tool_calls_made: total_tool_calls,
            halted_at_iteration_limit: true,
        })
    }
}
