//! E2E tests for the RPC HTTP server.
//!
//! Starts a real axum server, sends HTTP requests, verifies JSON-RPC responses.

use std::sync::Arc;
use tokio::sync::RwLock;

use nexus3::config::Config;
use nexus3::rpc::global_dispatcher::GlobalDispatcher;
use nexus3::rpc::http::ServerState;
use nexus3::rpc::pool::AgentPool;

async fn start_test_server(token: Option<String>) -> u16 {
    let config: Config = serde_json::from_str(nexus3::defaults::DEFAULT_CONFIG_JSON).unwrap();
    let pool = Arc::new(RwLock::new(AgentPool::new(config)));
    let global = GlobalDispatcher::new(Arc::clone(&pool));

    let state = ServerState {
        global,
        pool,
        token,
        last_activity: tokio::sync::Mutex::new(std::time::Instant::now()),
        idle_timeout_secs: 0, // Disabled for tests
    };

    // Bind to port 0 to let OS assign a free port
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();

    tokio::spawn(async move {
        let app = axum::Router::new()
            .route("/", axum::routing::post(global_handler))
            .route("/rpc", axum::routing::post(global_handler))
            .with_state(Arc::new(state));
        axum::serve(listener, app).await.unwrap();
    });

    // Wait briefly for server to start
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    port
}

async fn global_handler(
    axum::extract::State(state): axum::extract::State<Arc<ServerState>>,
    headers: axum::http::HeaderMap,
    axum::Json(request): axum::Json<nexus3::rpc::types::Request>,
) -> axum::response::Response {
    use axum::response::IntoResponse;
    use axum::http::StatusCode;

    if let Some(ref expected) = state.token {
        let auth = headers
            .get("authorization")
            .and_then(|v| v.to_str().ok());
        if !nexus3::rpc::auth::validate_token(auth, expected) {
            let resp = nexus3::rpc::protocol::make_error_response(
                request.id.clone(),
                -32000,
                "Authentication required",
                None,
            );
            return (StatusCode::UNAUTHORIZED, axum::Json(resp)).into_response();
        }
    }

    let response = state.global.handle(request).await;
    (StatusCode::OK, axum::Json(response)).into_response()
}

async fn rpc_request(
    port: u16,
    method: &str,
    params: serde_json::Value,
    token: Option<&str>,
) -> serde_json::Value {
    let client = reqwest::Client::new();
    let body = serde_json::json!({
        "jsonrpc": "2.0",
        "method": method,
        "params": params,
        "id": 1
    });

    let mut req = client
        .post(format!("http://127.0.0.1:{port}/rpc"))
        .json(&body);

    if let Some(t) = token {
        req = req.header("Authorization", format!("Bearer {t}"));
    }

    req.send().await.unwrap().json().await.unwrap()
}

#[tokio::test]
async fn test_rpc_list_agents_empty() {
    let port = start_test_server(None).await;
    let resp = rpc_request(port, "list_agents", serde_json::json!({}), None).await;

    assert!(resp["error"].is_null());
    assert_eq!(resp["result"]["agents"], serde_json::json!([]));
}

#[tokio::test]
async fn test_rpc_create_agent() {
    let port = start_test_server(None).await;

    // Agent creation requires API key — check we get either success or graceful error
    let resp = rpc_request(
        port,
        "create_agent",
        serde_json::json!({"agent_id": "worker-1"}),
        None,
    ).await;

    // Without API key, creation will fail with provider error — that's expected
    // With API key, it should succeed
    if resp["error"].is_null() {
        // Verify it appeared in list
        let list_resp = rpc_request(port, "list_agents", serde_json::json!({}), None).await;
        let agents = list_resp["result"]["agents"].as_array().unwrap();
        assert_eq!(agents.len(), 1);
        assert_eq!(agents[0], "worker-1");

        // Clean up
        rpc_request(port, "destroy_agent", serde_json::json!({"agent_id": "worker-1"}), None).await;
    } else {
        // Provider error is expected in CI without API keys
        assert!(resp["error"].is_object());
    }
}

#[tokio::test]
async fn test_rpc_destroy_nonexistent() {
    let port = start_test_server(None).await;

    let resp = rpc_request(port, "destroy_agent", serde_json::json!({"agent_id": "ghost"}), None).await;
    assert!(resp["error"].is_object());
}

#[tokio::test]
async fn test_rpc_unknown_method() {
    let port = start_test_server(None).await;
    let resp = rpc_request(port, "nonexistent", serde_json::json!({}), None).await;
    assert!(resp["error"].is_object());
    assert_eq!(resp["error"]["code"], -32601);
}

#[tokio::test]
async fn test_rpc_auth_required() {
    let port = start_test_server(Some("secret-token".into())).await;

    // No token
    let client = reqwest::Client::new();
    let body = serde_json::json!({
        "jsonrpc": "2.0",
        "method": "list_agents",
        "params": {},
        "id": 1
    });

    let resp = client
        .post(format!("http://127.0.0.1:{port}/rpc"))
        .json(&body)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 401);

    // With correct token
    let resp = rpc_request(port, "list_agents", serde_json::json!({}), Some("secret-token")).await;
    assert!(resp["error"].is_null());
}

#[tokio::test]
async fn test_rpc_shutdown() {
    let port = start_test_server(None).await;
    let resp = rpc_request(port, "shutdown_server", serde_json::json!({}), None).await;
    assert!(resp["error"].is_null());
    assert_eq!(resp["result"]["status"], "shutdown_requested");
}

#[tokio::test]
async fn test_rpc_invalid_agent_id() {
    let port = start_test_server(None).await;
    let resp = rpc_request(
        port,
        "create_agent",
        serde_json::json!({"agent_id": "bad agent id with spaces!"}),
        None,
    ).await;
    assert!(resp["error"].is_object());
}
