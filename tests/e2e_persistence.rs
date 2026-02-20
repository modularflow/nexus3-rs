//! E2E tests for session persistence — save, load, resume, Python compatibility.

use nexus3::session::persistence::{deserialize_session, serialize_session, SavedSession};
use nexus3::session::storage::SessionManager;

#[test]
fn test_full_session_lifecycle() {
    let dir = tempfile::tempdir().unwrap();
    let manager = SessionManager::new(dir.path().join("sessions"));

    // No sessions initially
    assert!(manager.list_sessions().is_empty());

    // Create and save
    let mut session = SavedSession::new("main-agent", "/home/user/project");
    session.model_alias = Some("sonnet".into());
    session.permission_level = "trusted".into();
    session.permission_preset = Some("trusted".into());
    session.system_prompt = "You are a test agent.".into();
    session.messages = vec![
        serde_json::json!({
            "role": "user",
            "content": "Hello"
        }),
        serde_json::json!({
            "role": "assistant",
            "content": "Hi! How can I help?"
        }),
    ];

    manager.save_session("my-project", &session).unwrap();

    // Verify exists
    assert!(manager.session_exists("my-project"));
    assert_eq!(manager.list_sessions(), vec!["my-project"]);

    // Load and verify
    let loaded = manager.load_session("my-project").unwrap();
    assert_eq!(loaded.agent_id, "main-agent");
    assert_eq!(loaded.working_directory, "/home/user/project");
    assert_eq!(loaded.model_alias, Some("sonnet".into()));
    assert_eq!(loaded.permission_level, "trusted");
    assert_eq!(loaded.messages.len(), 2);
    assert_eq!(loaded.system_prompt, "You are a test agent.");
    assert_eq!(loaded.schema_version, 1);
    assert_eq!(loaded.provenance, "user");

    // Delete
    manager.delete_session("my-project").unwrap();
    assert!(!manager.session_exists("my-project"));
}

#[test]
fn test_last_session_save_resume() {
    let dir = tempfile::tempdir().unwrap();
    let manager = SessionManager::new(dir.path().join("sessions"));

    let mut session = SavedSession::new("worker-1", "/tmp/sandbox");
    session.messages = vec![
        serde_json::json!({"role": "user", "content": "Do something"}),
        serde_json::json!({"role": "assistant", "content": "Done!"}),
        serde_json::json!({"role": "user", "content": "And another thing"}),
    ];
    session.model_alias = Some("haiku".into());

    // Save as last session (--resume target)
    manager.save_last_session(&session).unwrap();

    // Load (simulates --resume)
    let resumed = manager.load_last_session().unwrap();
    assert_eq!(resumed.agent_id, "worker-1");
    assert_eq!(resumed.messages.len(), 3);
    assert_eq!(resumed.model_alias, Some("haiku".into()));
}

#[test]
fn test_multiple_sessions() {
    let dir = tempfile::tempdir().unwrap();
    let manager = SessionManager::new(dir.path().join("sessions"));

    for name in ["alpha", "beta", "gamma"] {
        let session = SavedSession::new(name, "/tmp");
        manager.save_session(name, &session).unwrap();
    }

    let mut sessions = manager.list_sessions();
    sessions.sort();
    assert_eq!(sessions, vec!["alpha", "beta", "gamma"]);

    // Delete one
    manager.delete_session("beta").unwrap();
    let sessions = manager.list_sessions();
    assert_eq!(sessions.len(), 2);
    assert!(!sessions.contains(&"beta".to_string()));
}

#[test]
fn test_python_session_compatibility() {
    // Simulates a session saved by Python NEXUS3
    let python_json = r#"{
        "schema_version": 1,
        "agent_id": "python-worker",
        "created_at": "2026-01-22T10:30:00Z",
        "modified_at": "2026-01-22T14:45:00Z",
        "messages": [
            {"role": "user", "content": "What is 2+2?"},
            {"role": "assistant", "content": "4", "tool_calls": [], "meta": {}}
        ],
        "system_prompt": "You are helpful.",
        "system_prompt_path": "/home/user/.nexus3/NEXUS.md",
        "working_directory": "/home/user/project",
        "permission_level": "trusted",
        "permission_preset": "trusted",
        "disabled_tools": ["bash_safe"],
        "session_allowances": {},
        "model_alias": "sonnet",
        "token_usage": {"total": 1234, "available": 198766},
        "provenance": "user"
    }"#;

    let session = deserialize_session(python_json).unwrap();
    assert_eq!(session.agent_id, "python-worker");
    assert_eq!(session.messages.len(), 2);
    assert_eq!(session.model_alias, Some("sonnet".into()));
    assert_eq!(session.disabled_tools, vec!["bash_safe"]);
    assert_eq!(session.system_prompt_path, Some("/home/user/.nexus3/NEXUS.md".into()));

    // Re-serialize and verify roundtrip
    let json = serialize_session(&session).unwrap();
    let restored = deserialize_session(&json).unwrap();
    assert_eq!(restored.agent_id, "python-worker");
    assert_eq!(restored.schema_version, 1);
}

#[test]
fn test_session_with_tool_calls_in_messages() {
    let session_json = r#"{
        "schema_version": 1,
        "agent_id": "tool-user",
        "created_at": "2026-02-01T12:00:00Z",
        "modified_at": "2026-02-01T12:05:00Z",
        "messages": [
            {"role": "user", "content": "Read my config"},
            {
                "role": "assistant",
                "content": "",
                "tool_calls": [
                    {"id": "tc_1", "name": "read_file", "arguments": {"path": "/etc/config"}}
                ]
            },
            {"role": "tool", "content": "config contents here", "tool_call_id": "tc_1"},
            {"role": "assistant", "content": "Here's your config: ..."}
        ],
        "system_prompt": "",
        "working_directory": "/tmp",
        "permission_level": "sandboxed",
        "provenance": "rpc"
    }"#;

    let session = deserialize_session(session_json).unwrap();
    assert_eq!(session.messages.len(), 4);
    assert_eq!(session.permission_level, "sandboxed");
    assert_eq!(session.provenance, "rpc");
}

#[test]
fn test_session_minimal_fields() {
    // Only required fields — tests serde defaults
    let minimal_json = r#"{
        "schema_version": 1,
        "agent_id": "minimal",
        "created_at": "2026-01-01T00:00:00Z",
        "modified_at": "2026-01-01T00:00:00Z",
        "messages": [],
        "working_directory": "/tmp"
    }"#;

    let session = deserialize_session(minimal_json).unwrap();
    assert_eq!(session.agent_id, "minimal");
    assert_eq!(session.permission_level, "trusted"); // default
    assert_eq!(session.provenance, "user"); // default
    assert!(session.disabled_tools.is_empty());
    assert!(session.model_alias.is_none());
}
