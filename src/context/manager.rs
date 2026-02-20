//! Context manager — system prompt builder, message history, token budget.
//!
//! Builds the system prompt from instruction layers + git context + temporal info.
//! Maintains message list for the session.
//! Tracks token usage against available budget.
//!
//! The system prompt is cached and only rebuilt when explicitly invalidated
//! (e.g., after tool execution that may change git state, or on compaction).

use std::time::Instant;

use chrono::Local;

use crate::context::git_context::get_git_context;
use crate::context::loader::{get_system_info, load_context, InstructionLayer};
use crate::context::token_counter::{estimate_messages_tokens, estimate_tokens};
use crate::config::schema::ContextConfig;
use crate::core::types::{Message, Role};

/// How long to cache the system prompt before auto-refreshing (seconds).
const PROMPT_CACHE_TTL_SECS: u64 = 30;

/// Context manager — owns system prompt, message history, and token budget.
pub struct ContextManager {
    /// Base system prompt (from instruction layers, without temporal/git).
    base_prompt: String,
    /// Path layers for reference (used during compaction/context rebuild).
    #[allow(dead_code)]
    layers: Vec<InstructionLayer>,
    /// Conversation history.
    pub messages: Vec<Message>,
    /// Context window size in tokens.
    pub context_window: u32,
    /// Working directory.
    cwd: std::path::PathBuf,
    /// Whether in REPL mode.
    is_repl: bool,
    /// Cached full system prompt (with temporal/git).
    cached_prompt: Option<String>,
    /// Cached prompt token count.
    cached_prompt_tokens: Option<usize>,
    /// When the cache was last built.
    cache_built_at: Option<Instant>,
}

impl ContextManager {
    /// Create a new ContextManager from instruction layers.
    pub fn new(layers: Vec<InstructionLayer>, context_window: u32, cwd: std::path::PathBuf, is_repl: bool) -> Self {
        let base_prompt = if layers.is_empty() {
            "You are a helpful AI assistant.".to_string()
        } else {
            let sections: Vec<String> = layers
                .iter()
                .map(|l| {
                    let source = l
                        .path
                        .as_ref()
                        .map(|p| format!("\nSource: {}", p.display()))
                        .unwrap_or_default();
                    format!("## {}{}\n\n{}", l.label, source, l.content.trim())
                })
                .collect();
            format!("# System Configuration\n\n{}", sections.join("\n\n"))
        };

        Self {
            base_prompt,
            layers,
            messages: Vec::new(),
            context_window,
            cwd,
            is_repl,
            cached_prompt: None,
            cached_prompt_tokens: None,
            cache_built_at: None,
        }
    }

    /// Build from config (convenience).
    pub fn from_config(
        cwd: &std::path::Path,
        config: &ContextConfig,
        context_window: u32,
        is_repl: bool,
    ) -> Self {
        let layers = load_context(cwd, config);
        Self::new(layers, context_window, cwd.to_path_buf(), is_repl)
    }

    /// Build the full system prompt with temporal and git context.
    /// Use `get_system_prompt()` for cached access; this always rebuilds.
    /// Runs blocking I/O (git subprocesses, file reads) on a blocking thread.
    async fn build_system_prompt_fresh(&self) -> String {
        let cwd = self.cwd.clone();
        let is_repl = self.is_repl;
        let base_prompt = self.base_prompt.clone();

        tokio::task::spawn_blocking(move || {
            let now = Local::now();
            let datetime = format!(
                "Current date: {}, Current time: {} (local)",
                now.format("%Y-%m-%d"),
                now.format("%H:%M")
            );

            let git_ctx = get_git_context(&cwd).unwrap_or_default();
            let sys_info = get_system_info(&cwd, is_repl);

            let mut prompt = base_prompt;

            if !git_ctx.is_empty() {
                prompt.push_str("\n\n");
                prompt.push_str(&git_ctx);
            }

            prompt.push_str("\n\n");
            prompt.push_str(&sys_info);
            prompt.push_str("\n");
            prompt.push_str(&datetime);

            prompt
        })
        .await
        .unwrap_or_else(|e| format!("Error building system prompt: {e}"))
    }

    /// Get the cached system prompt, rebuilding if stale or invalidated.
    pub async fn get_system_prompt(&mut self) -> String {
        let needs_rebuild = match self.cache_built_at {
            None => true,
            Some(t) => t.elapsed().as_secs() >= PROMPT_CACHE_TTL_SECS,
        };

        if needs_rebuild {
            let prompt = self.build_system_prompt_fresh().await;
            self.cached_prompt_tokens = Some(estimate_tokens(&prompt));
            self.cached_prompt = Some(prompt);
            self.cache_built_at = Some(Instant::now());
        }

        self.cached_prompt.clone().unwrap()
    }

    /// Force cache invalidation (call after tool batches that may change git state).
    pub fn invalidate_prompt_cache(&mut self) {
        self.cached_prompt = None;
        self.cached_prompt_tokens = None;
        self.cache_built_at = None;
    }

    /// Append a message to the history.
    pub fn append(&mut self, message: Message) {
        self.messages.push(message);
    }

    /// Get all messages for API call (system + history).
    pub async fn get_messages_for_api(&mut self) -> Vec<Message> {
        let prompt = self.get_system_prompt().await;
        let system = Message {
            role: Role::System,
            content: prompt,
            tool_calls: Vec::new(),
            tool_call_id: None,
            meta: Default::default(),
        };
        let mut msgs = vec![system];
        msgs.extend(self.messages.clone());
        msgs
    }

    /// Estimate total tokens used (system prompt + messages).
    pub async fn estimate_used_tokens(&mut self) -> usize {
        let _ = self.get_system_prompt().await;
        let prompt_tokens = self.cached_prompt_tokens.unwrap_or(0);
        let msg_tokens = estimate_messages_tokens(&self.messages);
        prompt_tokens + msg_tokens
    }

    /// Available tokens remaining.
    pub async fn available_tokens(&mut self) -> usize {
        let used = self.estimate_used_tokens().await;
        (self.context_window as usize).saturating_sub(used)
    }

    /// Usage ratio (0.0 to 1.0).
    pub async fn usage_ratio(&mut self) -> f64 {
        let used = self.estimate_used_tokens().await as f64;
        let total = self.context_window as f64;
        if total == 0.0 {
            return 0.0;
        }
        (used / total).min(1.0)
    }

    /// Get the base prompt (without temporal/git).
    pub fn base_prompt(&self) -> &str {
        &self.base_prompt
    }

    /// Replace messages (used after compaction).
    pub fn replace_messages(&mut self, messages: Vec<Message>) {
        self.messages = messages;
    }
}

/// Build session start message with metadata.
pub fn get_session_start_str(
    agent_id: Option<&str>,
    preset: Option<&str>,
    cwd: Option<&str>,
) -> String {
    let now = Local::now();
    let mut parts = vec![format!("[Session started: {} (local)", now.format("%Y-%m-%d %H:%M"))];

    if let Some(id) = agent_id {
        parts.push(format!(" | Agent: {id}"));
    }
    if let Some(p) = preset {
        parts.push(format!(" | Preset: {p}"));
    }
    if let Some(c) = cwd {
        parts.push(format!(" | CWD: {c}"));
    }

    parts.push("]".into());
    parts.join("")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_context_manager_empty() {
        let mut cm = ContextManager::new(vec![], 200_000, "/tmp".into(), true);
        let prompt = cm.get_system_prompt().await;
        assert!(prompt.contains("helpful AI assistant"));
    }

    #[tokio::test]
    async fn test_context_manager_with_layers() {
        let layers = vec![InstructionLayer {
            label: "Test".into(),
            content: "You are a test agent.".into(),
            path: None,
        }];
        let mut cm = ContextManager::new(layers, 200_000, "/tmp".into(), true);
        let prompt = cm.get_system_prompt().await;
        assert!(prompt.contains("test agent"));
        assert!(prompt.contains("Current date:"));
    }

    #[tokio::test]
    async fn test_get_messages_for_api() {
        let mut cm = ContextManager::new(vec![], 200_000, "/tmp".into(), true);
        let msgs = cm.get_messages_for_api().await;
        assert_eq!(msgs.len(), 1);
        assert_eq!(msgs[0].role, Role::System);
    }

    #[test]
    fn test_session_start_str() {
        let s = get_session_start_str(Some("main"), Some("trusted"), Some("/tmp"));
        assert!(s.contains("Session started:"));
        assert!(s.contains("Agent: main"));
        assert!(s.contains("Preset: trusted"));
    }

    #[tokio::test]
    async fn test_usage_tracking() {
        let mut cm = ContextManager::new(vec![], 1000, "/tmp".into(), true);
        let used_before = cm.estimate_used_tokens().await;
        assert!(used_before > 0);

        cm.append(Message {
            role: Role::User,
            content: "Hello".into(),
            tool_calls: vec![],
            tool_call_id: None,
            meta: Default::default(),
        });

        let used_after = cm.estimate_used_tokens().await;
        assert!(used_after > used_before);
    }
}
