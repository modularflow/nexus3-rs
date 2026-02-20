//! E2E tests for the session turn loop using a mock provider.
//!
//! These tests verify the full pipeline:
//! session.send() → provider.stream() → tool dispatch → tool results → loop

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use async_trait::async_trait;
use futures::stream::{self, BoxStream};
use tokio::sync::Mutex;

use nexus3::core::interfaces::AsyncProvider;
use nexus3::core::permissions::PermissionLevel;
use nexus3::core::types::*;
use nexus3::context::manager::ContextManager;
use nexus3::session::dispatcher::ToolDispatcher;
use nexus3::session::session::{NoopCallback, Session};
use nexus3::skill::builtin;
use nexus3::skill::registry::SkillRegistry;
use nexus3::skill::services::DefaultServiceContainer;
use nexus3::skill::ServiceContainer;

/// Mock provider that returns scripted responses.
struct MockProvider {
    responses: Vec<Message>,
    call_count: AtomicUsize,
}

impl MockProvider {
    fn new(responses: Vec<Message>) -> Self {
        Self {
            responses,
            call_count: AtomicUsize::new(0),
        }
    }
}

#[async_trait]
impl AsyncProvider for MockProvider {
    async fn complete(
        &self,
        _messages: &[Message],
        _tools: Option<&[serde_json::Value]>,
    ) -> anyhow::Result<Message> {
        let idx = self.call_count.fetch_add(1, Ordering::SeqCst);
        let msg = self.responses.get(idx).cloned()
            .unwrap_or_else(|| Message::assistant("No more scripted responses"));
        Ok(msg)
    }

    fn stream<'a>(
        &'a self,
        _messages: &'a [Message],
        _tools: Option<&'a [serde_json::Value]>,
    ) -> BoxStream<'a, anyhow::Result<StreamEvent>> {
        let idx = self.call_count.fetch_add(1, Ordering::SeqCst);
        let msg = self.responses.get(idx).cloned()
            .unwrap_or_else(|| Message::assistant("No more scripted responses"));

        let mut events: Vec<anyhow::Result<StreamEvent>> = Vec::new();

        if !msg.content.is_empty() {
            events.push(Ok(StreamEvent::ContentDelta(ContentDelta { text: msg.content.clone() })));
        }

        for tc in &msg.tool_calls {
            events.push(Ok(StreamEvent::ToolCallStarted(ToolCallStarted {
                index: 0,
                id: tc.id.clone(),
                name: tc.name.clone(),
            })));
        }

        events.push(Ok(StreamEvent::StreamComplete(StreamComplete { message: msg })));

        Box::pin(stream::iter(events))
    }
}

fn build_session(provider: Arc<dyn AsyncProvider>) -> (Session, Vec<serde_json::Value>) {
    let cwd = std::env::current_dir().unwrap();
    let context = ContextManager::new(vec![], 200_000, cwd.clone(), true);
    let services: Arc<dyn ServiceContainer> = Arc::new(DefaultServiceContainer::new(
        cwd,
        PermissionLevel::Trusted,
        30.0,
    ));
    let mut skill_registry = SkillRegistry::new(services);
    builtin::register_all(&mut skill_registry);
    let tool_defs = skill_registry.get_definitions();
    let dispatcher = ToolDispatcher::new(Arc::new(Mutex::new(skill_registry)));

    let session = Session::new(provider, context, dispatcher, 10);
    (session, tool_defs)
}

#[tokio::test]
async fn test_session_simple_response() {
    let provider = Arc::new(MockProvider::new(vec![
        Message::assistant("Hello, I'm the assistant!"),
    ]));

    let (mut session, tools) = build_session(provider);
    let result = session.send("Hello", &tools, &NoopCallback).await.unwrap();

    assert_eq!(result.content, "Hello, I'm the assistant!");
    assert_eq!(result.tool_calls_made, 0);
    assert!(!result.halted_at_iteration_limit);
}

#[tokio::test]
async fn test_session_with_tool_call() {
    // First response: assistant calls read_file
    let tool_call_msg = Message {
        role: Role::Assistant,
        content: String::new(),
        tool_calls: vec![ToolCall {
            id: "tc_1".into(),
            name: "read_file".into(),
            arguments: serde_json::json!({"path": "/tmp/nexus3_test_e2e.txt"}),
        }],
        tool_call_id: None,
        meta: Default::default(),
    };

    // Second response: assistant with final answer
    let final_msg = Message::assistant("The file contains test content.");

    let provider = Arc::new(MockProvider::new(vec![tool_call_msg, final_msg]));
    let (mut session, tools) = build_session(provider);

    // Create the test file
    std::fs::write("/tmp/nexus3_test_e2e.txt", "test content").unwrap();

    let result = session.send("Read /tmp/nexus3_test_e2e.txt", &tools, &NoopCallback).await.unwrap();

    assert_eq!(result.content, "The file contains test content.");
    assert_eq!(result.tool_calls_made, 1);
    assert!(!result.halted_at_iteration_limit);

    // Verify context has messages: system?, user, assistant (tool call), tool result, assistant (final)
    let msgs = &session.context.messages;
    assert!(msgs.len() >= 4, "Expected at least 4 messages, got {}", msgs.len());

    // Clean up
    let _ = std::fs::remove_file("/tmp/nexus3_test_e2e.txt");
}

#[tokio::test]
async fn test_session_tool_error_handling() {
    // Ask to read a file that doesn't exist
    let tool_call_msg = Message {
        role: Role::Assistant,
        content: String::new(),
        tool_calls: vec![ToolCall {
            id: "tc_err".into(),
            name: "read_file".into(),
            arguments: serde_json::json!({"path": "/tmp/nexus3_nonexistent_file_xyz.txt"}),
        }],
        tool_call_id: None,
        meta: Default::default(),
    };

    let final_msg = Message::assistant("The file doesn't exist.");

    let provider = Arc::new(MockProvider::new(vec![tool_call_msg, final_msg]));
    let (mut session, tools) = build_session(provider);

    let result = session.send("Read a missing file", &tools, &NoopCallback).await.unwrap();

    assert_eq!(result.content, "The file doesn't exist.");
    assert_eq!(result.tool_calls_made, 1);

    // The tool result message should contain an error
    let tool_msg = session.context.messages.iter()
        .find(|m| m.role == Role::Tool)
        .expect("Should have a tool result message");
    assert!(
        tool_msg.content.contains("Error") || tool_msg.content.contains("error") || tool_msg.content.contains("No such file"),
        "Tool result should indicate error, got: {}",
        tool_msg.content
    );
}

#[tokio::test]
async fn test_session_unknown_tool() {
    let tool_call_msg = Message {
        role: Role::Assistant,
        content: String::new(),
        tool_calls: vec![ToolCall {
            id: "tc_unk".into(),
            name: "nonexistent_tool_xyz".into(),
            arguments: serde_json::json!({}),
        }],
        tool_call_id: None,
        meta: Default::default(),
    };

    let final_msg = Message::assistant("I couldn't use that tool.");

    let provider = Arc::new(MockProvider::new(vec![tool_call_msg, final_msg]));
    let (mut session, tools) = build_session(provider);

    let result = session.send("Use a fake tool", &tools, &NoopCallback).await.unwrap();
    assert_eq!(result.tool_calls_made, 1);

    let tool_msg = session.context.messages.iter()
        .find(|m| m.role == Role::Tool)
        .expect("Should have a tool result message");
    assert!(tool_msg.content.contains("Unknown tool"));
}

#[tokio::test]
async fn test_session_multi_turn() {
    let provider = Arc::new(MockProvider::new(vec![
        Message::assistant("First response."),
        Message::assistant("Second response."),
    ]));

    let (mut session, tools) = build_session(provider);

    let r1 = session.send("Turn 1", &tools, &NoopCallback).await.unwrap();
    assert_eq!(r1.content, "First response.");

    let r2 = session.send("Turn 2", &tools, &NoopCallback).await.unwrap();
    assert_eq!(r2.content, "Second response.");

    // Should have 4 messages: user1, assistant1, user2, assistant2
    assert!(session.context.messages.len() >= 4);
}

#[tokio::test]
async fn test_session_callback_tracking() {
    use std::sync::Mutex as StdMutex;

    struct TrackingCallback {
        content_chunks: StdMutex<Vec<String>>,
        tools_started: StdMutex<Vec<String>>,
        tools_completed: StdMutex<Vec<String>>,
        stream_completes: AtomicUsize,
    }

    impl nexus3::session::session::SessionCallback for TrackingCallback {
        fn on_content(&self, text: &str) {
            self.content_chunks.lock().unwrap().push(text.to_string());
        }
        fn on_tool_started(&self, name: &str) {
            self.tools_started.lock().unwrap().push(name.to_string());
        }
        fn on_tool_complete(&self, name: &str, _result: &ToolResult) {
            self.tools_completed.lock().unwrap().push(name.to_string());
        }
        fn on_stream_complete(&self) {
            self.stream_completes.fetch_add(1, Ordering::Relaxed);
        }
    }

    let tool_call_msg = Message {
        role: Role::Assistant,
        content: String::new(),
        tool_calls: vec![ToolCall {
            id: "tc_track".into(),
            name: "list_directory".into(),
            arguments: serde_json::json!({"path": "/tmp"}),
        }],
        tool_call_id: None,
        meta: Default::default(),
    };

    let provider = Arc::new(MockProvider::new(vec![
        tool_call_msg,
        Message::assistant("Done listing."),
    ]));

    let (mut session, tools) = build_session(provider);
    let callback = TrackingCallback {
        content_chunks: StdMutex::new(Vec::new()),
        tools_started: StdMutex::new(Vec::new()),
        tools_completed: StdMutex::new(Vec::new()),
        stream_completes: AtomicUsize::new(0),
    };

    session.send("List /tmp", &tools, &callback).await.unwrap();

    // Should have seen a tool started notification
    assert!(!callback.tools_started.lock().unwrap().is_empty());
    // The tool completed callback fires from the session loop, not from stream events
    assert!(!callback.tools_completed.lock().unwrap().is_empty());
    // Stream complete fires for each provider call
    assert!(callback.stream_completes.load(Ordering::Relaxed) >= 1);
}
