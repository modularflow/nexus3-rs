//! Session persistence — SavedSession schema, serialize/deserialize.
//!
//! Compatible with Python's schema_version 1 format.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// Saved session format (matches Python schema_version 1).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedSession {
    pub schema_version: u32,
    pub agent_id: String,
    pub created_at: DateTime<Utc>,
    pub modified_at: DateTime<Utc>,
    pub messages: Vec<serde_json::Value>,
    #[serde(default)]
    pub system_prompt: String,
    #[serde(default)]
    pub system_prompt_path: Option<String>,
    pub working_directory: String,
    #[serde(default = "default_permission_level")]
    pub permission_level: String,
    #[serde(default)]
    pub permission_preset: Option<String>,
    #[serde(default)]
    pub disabled_tools: Vec<String>,
    #[serde(default)]
    pub session_allowances: serde_json::Value,
    #[serde(default)]
    pub model_alias: Option<String>,
    #[serde(default)]
    pub token_usage: serde_json::Value,
    #[serde(default = "default_provenance")]
    pub provenance: String,
}

fn default_permission_level() -> String {
    "trusted".into()
}

fn default_provenance() -> String {
    "user".into()
}

impl SavedSession {
    /// Create a new session with defaults.
    pub fn new(agent_id: &str, working_directory: &str) -> Self {
        let now = Utc::now();
        Self {
            schema_version: 1,
            agent_id: agent_id.to_string(),
            created_at: now,
            modified_at: now,
            messages: Vec::new(),
            system_prompt: String::new(),
            system_prompt_path: None,
            working_directory: working_directory.to_string(),
            permission_level: "trusted".into(),
            permission_preset: Some("trusted".into()),
            disabled_tools: Vec::new(),
            session_allowances: serde_json::json!({}),
            model_alias: None,
            token_usage: serde_json::json!({}),
            provenance: "user".into(),
        }
    }
}

/// Serialize session to JSON string.
pub fn serialize_session(session: &SavedSession) -> anyhow::Result<String> {
    let json = serde_json::to_string_pretty(session)?;
    Ok(json)
}

/// Deserialize session from JSON string.
pub fn deserialize_session(json: &str) -> anyhow::Result<SavedSession> {
    let session: SavedSession = serde_json::from_str(json)?;
    Ok(session)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_new_session() {
        let session = SavedSession::new("main", "/tmp");
        assert_eq!(session.schema_version, 1);
        assert_eq!(session.agent_id, "main");
        assert_eq!(session.provenance, "user");
    }

    #[test]
    fn test_round_trip() {
        let session = SavedSession::new("test", "/home/user");
        let json = serialize_session(&session).unwrap();
        let restored = deserialize_session(&json).unwrap();
        assert_eq!(restored.agent_id, "test");
        assert_eq!(restored.working_directory, "/home/user");
    }

    #[test]
    fn test_deserialize_python_format() {
        let json = r#"{
            "schema_version": 1,
            "agent_id": "worker-1",
            "created_at": "2026-01-22T10:30:00Z",
            "modified_at": "2026-01-22T14:45:00Z",
            "messages": [],
            "system_prompt": "You are helpful.",
            "working_directory": "/home/user/project",
            "permission_level": "trusted",
            "permission_preset": "trusted",
            "disabled_tools": [],
            "model_alias": "sonnet",
            "provenance": "user"
        }"#;

        let session = deserialize_session(json).unwrap();
        assert_eq!(session.agent_id, "worker-1");
        assert_eq!(session.model_alias, Some("sonnet".into()));
    }
}
