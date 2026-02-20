//! Nexus inter-agent skills: create, destroy, send, status, cancel, shutdown.
//!
//! These skills communicate with the NEXUS3 HTTP server via NexusClient.
//! Port discovery: check NEXUS_PORT env, then default 8765.

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use reqwest::Client;

use crate::core::types::ToolResult;
use crate::skill::base::Skill;
use crate::skill::registry::SkillRegistry;
use crate::skill::services::ServiceContainer;

fn discover_port(args: &serde_json::Value) -> u16 {
    if let Some(port) = args.get("port").and_then(|v| v.as_u64()) {
        return port as u16;
    }
    std::env::var("NEXUS_PORT")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(8765)
}

fn discover_token(port: u16) -> Option<String> {
    let nexus_dir = dirs::home_dir()?.join(".nexus3");
    // Try port-specific token first
    let port_token = nexus_dir.join(format!("rpc-{port}.token"));
    if let Ok(token) = std::fs::read_to_string(&port_token) {
        let t = token.trim().to_string();
        if !t.is_empty() { return Some(t); }
    }
    // Fall back to default token
    let default_token = nexus_dir.join("rpc.token");
    if let Ok(token) = std::fs::read_to_string(&default_token) {
        let t = token.trim().to_string();
        if !t.is_empty() { return Some(t); }
    }
    None
}

async fn rpc_call(port: u16, path: &str, method: &str, params: serde_json::Value) -> Result<serde_json::Value, String> {
    let url = format!("http://127.0.0.1:{port}{path}");
    let token = discover_token(port);

    let body = serde_json::json!({
        "jsonrpc": "2.0",
        "method": method,
        "params": params,
        "id": 1
    });

    let client = Client::new();
    let mut req = client
        .post(&url)
        .json(&body)
        .timeout(Duration::from_secs(120));

    if let Some(ref token) = token {
        req = req.bearer_auth(token);
    }

    let resp = req.send().await.map_err(|e| format!("Connection failed: {e}"))?;
    let status = resp.status();
    let json: serde_json::Value = resp.json().await.map_err(|e| format!("Invalid response: {e}"))?;

    if !status.is_success() {
        return Err(format!("HTTP {status}: {json}"));
    }

    if let Some(error) = json.get("error") {
        let msg = error.get("message").and_then(|m| m.as_str()).unwrap_or("Unknown error");
        return Err(msg.to_string());
    }

    Ok(json.get("result").cloned().unwrap_or(serde_json::Value::Null))
}

/// Register all nexus inter-agent skills.
pub fn register(registry: &mut SkillRegistry) {
    registry.register(
        "nexus_create",
        Box::new(|svc| Arc::new(NexusCreateSkill { services: svc })),
        "Create a new agent on the server",
        serde_json::json!({
            "type": "object",
            "properties": {
                "agent_id": {"type": "string", "description": "Agent ID to create"},
                "preset": {"type": "string", "description": "Permission preset (trusted/sandboxed)"},
                "cwd": {"type": "string", "description": "Working directory for the agent"},
                "model": {"type": "string", "description": "Model alias for the agent"},
                "initial_message": {"type": "string", "description": "Message to send immediately after creation"},
                "port": {"type": "integer", "description": "Server port (default: 8765)"}
            },
            "required": ["agent_id"]
        }),
    );

    registry.register(
        "nexus_destroy",
        Box::new(|svc| Arc::new(NexusDestroySkill { services: svc })),
        "Remove an agent from the server",
        serde_json::json!({
            "type": "object",
            "properties": {
                "agent_id": {"type": "string", "description": "Agent ID to destroy"},
                "port": {"type": "integer", "description": "Server port (default: 8765)"}
            },
            "required": ["agent_id"]
        }),
    );

    registry.register(
        "nexus_send",
        Box::new(|svc| Arc::new(NexusSendSkill { services: svc })),
        "Send a message to an agent",
        serde_json::json!({
            "type": "object",
            "properties": {
                "agent_id": {"type": "string", "description": "Target agent ID"},
                "content": {"type": "string", "description": "Message content"},
                "port": {"type": "integer", "description": "Server port (default: 8765)"}
            },
            "required": ["agent_id", "content"]
        }),
    );

    registry.register(
        "nexus_status",
        Box::new(|svc| Arc::new(NexusStatusSkill { services: svc })),
        "Get agent tokens and context status",
        serde_json::json!({
            "type": "object",
            "properties": {
                "agent_id": {"type": "string", "description": "Agent ID to query"},
                "port": {"type": "integer", "description": "Server port (default: 8765)"}
            },
            "required": ["agent_id"]
        }),
    );

    registry.register(
        "nexus_cancel",
        Box::new(|svc| Arc::new(NexusCancelSkill { services: svc })),
        "Cancel an in-progress request",
        serde_json::json!({
            "type": "object",
            "properties": {
                "agent_id": {"type": "string", "description": "Agent ID"},
                "request_id": {"type": "string", "description": "Request ID to cancel"},
                "port": {"type": "integer", "description": "Server port (default: 8765)"}
            },
            "required": ["agent_id", "request_id"]
        }),
    );

    registry.register(
        "nexus_shutdown",
        Box::new(|_svc| Arc::new(NexusShutdownSkill)),
        "Shutdown the entire server",
        serde_json::json!({
            "type": "object",
            "properties": {
                "port": {"type": "integer", "description": "Server port (default: 8765)"}
            }
        }),
    );
}

// ── nexus_create ───────────────────────────────────────────────────────────

struct NexusCreateSkill {
    #[allow(dead_code)]
    services: Arc<dyn ServiceContainer>,
}

#[async_trait]
impl Skill for NexusCreateSkill {
    fn name(&self) -> &str { "nexus_create" }
    fn description(&self) -> &str { "Create a new agent" }
    fn parameters(&self) -> serde_json::Value { serde_json::json!({}) }

    async fn execute(&self, args: serde_json::Value) -> ToolResult {
        let agent_id = args.get("agent_id").and_then(|v| v.as_str()).unwrap_or("");
        if agent_id.is_empty() {
            return ToolResult::err("agent_id is required");
        }
        let port = discover_port(&args);

        let mut params = serde_json::json!({"agent_id": agent_id});
        if let Some(preset) = args.get("preset") {
            params["preset"] = preset.clone();
        }
        if let Some(cwd) = args.get("cwd") {
            params["cwd"] = cwd.clone();
        }
        if let Some(model) = args.get("model") {
            params["model"] = model.clone();
        }

        match rpc_call(port, "/", "create_agent", params).await {
            Ok(_) => {
                let mut msg = format!("Created agent '{agent_id}'");
                if let Some(initial) = args.get("initial_message").and_then(|v| v.as_str()) {
                    let send_params = serde_json::json!({"content": initial});
                    match rpc_call(port, &format!("/agent/{agent_id}"), "send", send_params).await {
                        Ok(resp) => {
                            let content = resp.get("content").and_then(|c| c.as_str()).unwrap_or("(no response)");
                            msg.push_str(&format!("\nInitial response: {content}"));
                        }
                        Err(e) => {
                            msg.push_str(&format!("\nInitial message failed: {e}"));
                        }
                    }
                }
                ToolResult::ok(msg)
            }
            Err(e) => ToolResult::err(format!("Failed to create agent: {e}")),
        }
    }
}

// ── nexus_destroy ──────────────────────────────────────────────────────────

struct NexusDestroySkill {
    #[allow(dead_code)]
    services: Arc<dyn ServiceContainer>,
}

#[async_trait]
impl Skill for NexusDestroySkill {
    fn name(&self) -> &str { "nexus_destroy" }
    fn description(&self) -> &str { "Remove an agent" }
    fn parameters(&self) -> serde_json::Value { serde_json::json!({}) }

    async fn execute(&self, args: serde_json::Value) -> ToolResult {
        let agent_id = args.get("agent_id").and_then(|v| v.as_str()).unwrap_or("");
        if agent_id.is_empty() {
            return ToolResult::err("agent_id is required");
        }
        let port = discover_port(&args);

        match rpc_call(port, "/", "destroy_agent", serde_json::json!({"agent_id": agent_id})).await {
            Ok(_) => ToolResult::ok(format!("Destroyed agent '{agent_id}'")),
            Err(e) => ToolResult::err(format!("Failed to destroy agent: {e}")),
        }
    }
}

// ── nexus_send ─────────────────────────────────────────────────────────────

struct NexusSendSkill {
    #[allow(dead_code)]
    services: Arc<dyn ServiceContainer>,
}

#[async_trait]
impl Skill for NexusSendSkill {
    fn name(&self) -> &str { "nexus_send" }
    fn description(&self) -> &str { "Send message to an agent" }
    fn parameters(&self) -> serde_json::Value { serde_json::json!({}) }

    async fn execute(&self, args: serde_json::Value) -> ToolResult {
        let agent_id = args.get("agent_id").and_then(|v| v.as_str()).unwrap_or("");
        let content = args.get("content").and_then(|v| v.as_str()).unwrap_or("");
        if agent_id.is_empty() || content.is_empty() {
            return ToolResult::err("agent_id and content are required");
        }
        let port = discover_port(&args);

        match rpc_call(port, &format!("/agent/{agent_id}"), "send", serde_json::json!({"content": content})).await {
            Ok(result) => {
                let response_content = result.get("content").and_then(|c| c.as_str()).unwrap_or("");
                ToolResult::ok(response_content.to_string())
            }
            Err(e) => ToolResult::err(format!("Failed to send: {e}")),
        }
    }
}

// ── nexus_status ───────────────────────────────────────────────────────────

struct NexusStatusSkill {
    #[allow(dead_code)]
    services: Arc<dyn ServiceContainer>,
}

#[async_trait]
impl Skill for NexusStatusSkill {
    fn name(&self) -> &str { "nexus_status" }
    fn description(&self) -> &str { "Get agent status" }
    fn parameters(&self) -> serde_json::Value { serde_json::json!({}) }

    async fn execute(&self, args: serde_json::Value) -> ToolResult {
        let agent_id = args.get("agent_id").and_then(|v| v.as_str()).unwrap_or("");
        if agent_id.is_empty() {
            return ToolResult::err("agent_id is required");
        }
        let port = discover_port(&args);

        match rpc_call(port, &format!("/agent/{agent_id}"), "get_tokens", serde_json::json!({})).await {
            Ok(result) => ToolResult::ok(serde_json::to_string_pretty(&result).unwrap_or_default()),
            Err(e) => ToolResult::err(format!("Failed to get status: {e}")),
        }
    }
}

// ── nexus_cancel ───────────────────────────────────────────────────────────

struct NexusCancelSkill {
    #[allow(dead_code)]
    services: Arc<dyn ServiceContainer>,
}

#[async_trait]
impl Skill for NexusCancelSkill {
    fn name(&self) -> &str { "nexus_cancel" }
    fn description(&self) -> &str { "Cancel in-progress request" }
    fn parameters(&self) -> serde_json::Value { serde_json::json!({}) }

    async fn execute(&self, args: serde_json::Value) -> ToolResult {
        let agent_id = args.get("agent_id").and_then(|v| v.as_str()).unwrap_or("");
        let request_id = args.get("request_id").and_then(|v| v.as_str()).unwrap_or("");
        if agent_id.is_empty() || request_id.is_empty() {
            return ToolResult::err("agent_id and request_id are required");
        }
        let port = discover_port(&args);

        match rpc_call(port, &format!("/agent/{agent_id}"), "cancel", serde_json::json!({"request_id": request_id})).await {
            Ok(_) => ToolResult::ok(format!("Cancelled request {request_id} on agent '{agent_id}'")),
            Err(e) => ToolResult::err(format!("Failed to cancel: {e}")),
        }
    }
}

// ── nexus_shutdown ─────────────────────────────────────────────────────────

struct NexusShutdownSkill;

#[async_trait]
impl Skill for NexusShutdownSkill {
    fn name(&self) -> &str { "nexus_shutdown" }
    fn description(&self) -> &str { "Shutdown the server" }
    fn parameters(&self) -> serde_json::Value { serde_json::json!({}) }

    async fn execute(&self, args: serde_json::Value) -> ToolResult {
        let port = discover_port(&args);

        match rpc_call(port, "/", "shutdown_server", serde_json::json!({})).await {
            Ok(_) => ToolResult::ok(format!("Server shutdown initiated on port {port}")),
            Err(e) => ToolResult::err(format!("Failed to shutdown: {e}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_discover_port_default() {
        let port = discover_port(&serde_json::json!({}));
        assert_eq!(port, 8765);
    }

    #[test]
    fn test_discover_port_from_args() {
        let port = discover_port(&serde_json::json!({"port": 9000}));
        assert_eq!(port, 9000);
    }

    #[tokio::test]
    async fn test_nexus_create_empty_id() {
        let svc: Arc<dyn ServiceContainer> = Arc::new(
            crate::skill::services::DefaultServiceContainer::new(
                "/tmp".into(),
                crate::core::permissions::PermissionLevel::Trusted,
                30.0,
            ),
        );
        let skill = NexusCreateSkill { services: svc };
        let result = skill.execute(serde_json::json!({})).await;
        assert!(!result.success());
        assert!(result.error.contains("agent_id"));
    }
}
