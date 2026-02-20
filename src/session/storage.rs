//! Session storage — load/save named sessions to disk.
//!
//! SessionManager: session_exists(name), load_session(name), save_session(name, data)
//! Path: ~/.nexus3/sessions/{name}.json

use std::path::PathBuf;

use crate::session::persistence::{deserialize_session, serialize_session, SavedSession};

/// Manages persisted named sessions on disk.
pub struct SessionManager {
    sessions_dir: PathBuf,
}

impl SessionManager {
    pub fn new(sessions_dir: PathBuf) -> Self {
        Self { sessions_dir }
    }

    /// Default path: ~/.nexus3/sessions/
    pub fn default_path() -> Option<PathBuf> {
        dirs::home_dir().map(|h| h.join(".nexus3").join("sessions"))
    }

    /// Check if a named session exists on disk.
    pub fn session_exists(&self, name: &str) -> bool {
        self.session_path(name).is_file()
    }

    /// List all saved session names.
    pub fn list_sessions(&self) -> Vec<String> {
        let mut sessions = Vec::new();
        if let Ok(entries) = std::fs::read_dir(&self.sessions_dir) {
            for entry in entries.filter_map(|e| e.ok()) {
                if let Some(name) = entry
                    .file_name()
                    .to_str()
                    .and_then(|n| n.strip_suffix(".json"))
                {
                    sessions.push(name.to_string());
                }
            }
        }
        sessions.sort();
        sessions
    }

    /// Load a named session from disk.
    pub fn load_session(&self, name: &str) -> anyhow::Result<SavedSession> {
        let path = self.session_path(name);
        let json = std::fs::read_to_string(&path)
            .map_err(|e| anyhow::anyhow!("Cannot read session '{}': {e}", path.display()))?;
        deserialize_session(&json)
    }

    /// Save a session to disk.
    pub fn save_session(&self, name: &str, session: &SavedSession) -> anyhow::Result<()> {
        // Ensure directory exists
        std::fs::create_dir_all(&self.sessions_dir)?;

        let path = self.session_path(name);
        let json = serialize_session(session)?;
        std::fs::write(&path, json)?;
        Ok(())
    }

    /// Delete a saved session.
    pub fn delete_session(&self, name: &str) -> anyhow::Result<()> {
        let path = self.session_path(name);
        if path.exists() {
            std::fs::remove_file(&path)?;
        }
        Ok(())
    }

    /// Save last-session.json (auto-saved on exit for --resume).
    pub fn save_last_session(&self, session: &SavedSession) -> anyhow::Result<()> {
        let parent = self
            .sessions_dir
            .parent()
            .unwrap_or(&self.sessions_dir);
        std::fs::create_dir_all(parent)?;
        let path = parent.join("last-session.json");
        let json = serialize_session(session)?;
        std::fs::write(path, json)?;
        Ok(())
    }

    /// Load last-session.json (for --resume).
    pub fn load_last_session(&self) -> anyhow::Result<SavedSession> {
        let parent = self
            .sessions_dir
            .parent()
            .unwrap_or(&self.sessions_dir);
        let path = parent.join("last-session.json");
        let json = std::fs::read_to_string(&path)
            .map_err(|e| anyhow::anyhow!("No last session to resume: {e}"))?;
        deserialize_session(&json)
    }

    fn session_path(&self, name: &str) -> PathBuf {
        self.sessions_dir.join(format!("{name}.json"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_session_manager_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let manager = SessionManager::new(dir.path().join("sessions"));

        assert!(!manager.session_exists("test"));
        assert!(manager.list_sessions().is_empty());

        let session = SavedSession::new("test-agent", "/tmp");
        manager.save_session("test", &session).unwrap();

        assert!(manager.session_exists("test"));
        assert_eq!(manager.list_sessions(), vec!["test"]);

        let loaded = manager.load_session("test").unwrap();
        assert_eq!(loaded.agent_id, "test-agent");

        manager.delete_session("test").unwrap();
        assert!(!manager.session_exists("test"));
    }

    #[test]
    fn test_last_session() {
        let dir = tempfile::tempdir().unwrap();
        let manager = SessionManager::new(dir.path().join("sessions"));

        let session = SavedSession::new("main", "/home/user");
        manager.save_last_session(&session).unwrap();

        let loaded = manager.load_last_session().unwrap();
        assert_eq!(loaded.agent_id, "main");
    }
}
