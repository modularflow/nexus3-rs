//! Async HTTP client for Nexus JSON-RPC servers.
//!
//! NexusClient - connect to server, send RPC requests.
//! Methods: create_agent, destroy_agent, send, get_status, etc.
//! Auto-discover URL and token from config.

use reqwest::Client;
use std::time::Duration;

/// Async HTTP client for Nexus JSON-RPC.
/// TODO: Implement - build URL, add auth header, send JSON-RPC.
#[allow(dead_code)]
pub struct NexusClient {
    base_url: String,
    timeout: Duration,
    api_key: Option<String>,
    client: Client,
}

impl NexusClient {
    pub fn new(url: Option<&str>, timeout_secs: f64, api_key: Option<&str>) -> anyhow::Result<Self> {
        let base_url = url
            .map(|s| s.to_string())
            .unwrap_or_else(|| "http://127.0.0.1:8765".to_string());
        Ok(Self {
            base_url,
            timeout: Duration::from_secs_f64(timeout_secs),
            api_key: api_key.map(String::from),
            client: Client::new(),
        })
    }

    /// Send message to agent.
    pub async fn send(&self, _agent_id: &str, _content: &str) -> anyhow::Result<serde_json::Value> {
        anyhow::bail!("NexusClient::send not yet implemented")
    }

    /// Create agent.
    pub async fn create_agent(&self, _agent_id: &str, _params: serde_json::Value) -> anyhow::Result<serde_json::Value> {
        anyhow::bail!("NexusClient::create_agent not yet implemented")
    }

    /// Destroy agent.
    pub async fn destroy_agent(&self, _agent_id: &str) -> anyhow::Result<()> {
        anyhow::bail!("NexusClient::destroy_agent not yet implemented")
    }
}
