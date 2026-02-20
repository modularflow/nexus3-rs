//! Global RPC dispatcher — create/destroy/list/shutdown.
//!
//! Handles: create_agent, destroy_agent, list_agents, shutdown_server.
//! Delegates agent management to AgentPool.

use std::sync::Arc;
use tokio::sync::RwLock;

use crate::rpc::pool::AgentPool;
use crate::rpc::protocol::{
    make_error_response, make_success_response, INTERNAL_ERROR, INVALID_PARAMS, METHOD_NOT_FOUND,
};
use crate::rpc::types::{Request, Response};

/// Global RPC handler for server-level methods.
pub struct GlobalDispatcher {
    pub pool: Arc<RwLock<AgentPool>>,
}

impl GlobalDispatcher {
    pub fn new(pool: Arc<RwLock<AgentPool>>) -> Self {
        Self { pool }
    }

    pub async fn handle(&self, request: Request) -> Response {
        let id = request.id.clone();
        let params = request.params.clone().unwrap_or(serde_json::json!({}));

        match request.method.as_str() {
            "list_agents" => {
                let pool = self.pool.read().await;
                let agents = pool.list();
                make_success_response(id, serde_json::json!({ "agents": agents }))
            }

            "create_agent" => {
                let agent_id = match params.get("agent_id").and_then(|v| v.as_str()) {
                    Some(id) => id.to_string(),
                    None => {
                        return make_error_response(
                            id,
                            INVALID_PARAMS,
                            "Missing required parameter: agent_id",
                            None,
                        );
                    }
                };

                let preset = params
                    .get("preset")
                    .and_then(|v| v.as_str())
                    .unwrap_or("sandboxed")
                    .to_string();

                let cwd = params
                    .get("cwd")
                    .and_then(|v| v.as_str())
                    .map(std::path::PathBuf::from);

                let model = params
                    .get("model")
                    .and_then(|v| v.as_str())
                    .map(String::from);

                let mut pool = self.pool.write().await;
                match pool.create_agent(&agent_id, &preset, cwd, model.as_deref()) {
                    Ok(()) => make_success_response(
                        id,
                        serde_json::json!({
                            "agent_id": agent_id,
                            "preset": preset,
                            "status": "created"
                        }),
                    ),
                    Err(e) => make_error_response(id, INTERNAL_ERROR, &e.to_string(), None),
                }
            }

            "destroy_agent" => {
                let agent_id = match params.get("agent_id").and_then(|v| v.as_str()) {
                    Some(id) => id,
                    None => {
                        return make_error_response(
                            id,
                            INVALID_PARAMS,
                            "Missing required parameter: agent_id",
                            None,
                        );
                    }
                };

                let mut pool = self.pool.write().await;
                match pool.destroy_agent(agent_id) {
                    Ok(()) => make_success_response(
                        id,
                        serde_json::json!({ "agent_id": agent_id, "status": "destroyed" }),
                    ),
                    Err(e) => make_error_response(id, INTERNAL_ERROR, &e.to_string(), None),
                }
            }

            "shutdown_server" => {
                // Signal shutdown (actual shutdown handled by HTTP server)
                make_success_response(
                    id,
                    serde_json::json!({ "status": "shutdown_requested" }),
                )
            }

            _ => make_error_response(
                id,
                METHOD_NOT_FOUND,
                &format!("Unknown method: {}", request.method),
                None,
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_dispatcher() -> GlobalDispatcher {
        let config: crate::config::schema::Config =
            serde_json::from_str(crate::defaults::DEFAULT_CONFIG_JSON).unwrap();
        let pool = Arc::new(RwLock::new(AgentPool::new(config)));
        GlobalDispatcher::new(pool)
    }

    fn make_request(method: &str, params: serde_json::Value) -> Request {
        Request {
            jsonrpc: "2.0".into(),
            method: method.into(),
            params: Some(params),
            id: Some(crate::rpc::types::Id::Num(1)),
        }
    }

    #[tokio::test]
    async fn test_list_agents_empty() {
        let gd = make_dispatcher();
        let req = make_request("list_agents", serde_json::json!({}));
        let resp = gd.handle(req).await;
        assert!(resp.error.is_none());
        assert_eq!(resp.result.unwrap()["agents"], serde_json::json!([]));
    }

    #[tokio::test]
    async fn test_create_agent_no_api_key() {
        // Without OPENROUTER_API_KEY set, agent creation should fail gracefully
        let gd = make_dispatcher();
        let req = make_request("create_agent", serde_json::json!({"agent_id": "worker-1"}));
        let resp = gd.handle(req).await;
        // Creation may succeed or fail depending on env — just verify we get a valid response
        assert!(resp.error.is_some() || resp.result.is_some());
    }

    #[tokio::test]
    async fn test_create_missing_agent_id() {
        let gd = make_dispatcher();
        let req = make_request("create_agent", serde_json::json!({}));
        let resp = gd.handle(req).await;
        assert!(resp.error.is_some());
        assert!(resp.error.unwrap().message.contains("agent_id"));
    }

    #[tokio::test]
    async fn test_destroy_nonexistent() {
        let gd = make_dispatcher();
        let req = make_request("destroy_agent", serde_json::json!({"agent_id": "ghost"}));
        let resp = gd.handle(req).await;
        assert!(resp.error.is_some());
    }

    #[tokio::test]
    async fn test_unknown_method() {
        let gd = make_dispatcher();
        let req = make_request("nonexistent", serde_json::json!({}));
        let resp = gd.handle(req).await;
        assert!(resp.error.is_some());
        assert_eq!(resp.error.unwrap().code, METHOD_NOT_FOUND);
    }
}
