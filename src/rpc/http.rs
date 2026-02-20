//! HTTP server for JSON-RPC.
//!
//! POST / or /rpc -> GlobalDispatcher
//! POST /agent/{id} -> Per-agent Dispatcher
//! Auth: `Authorization: Bearer <token>`

use std::sync::Arc;
use std::time::Instant;

use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
    routing::post,
    Json, Router,
};
use tokio::sync::{Mutex, RwLock};

use crate::rpc::auth::validate_token;
use crate::rpc::global_dispatcher::GlobalDispatcher;
use crate::rpc::pool::AgentPool;
use crate::rpc::protocol::{make_error_response, make_success_response, INTERNAL_ERROR};
use crate::rpc::types::Request;

/// Shared server state.
pub struct ServerState {
    pub global: GlobalDispatcher,
    pub pool: Arc<RwLock<AgentPool>>,
    pub token: Option<String>,
    /// Tracks last RPC activity for idle timeout.
    pub last_activity: Mutex<Instant>,
    /// Idle timeout duration (0 = disabled).
    pub idle_timeout_secs: u64,
}

impl ServerState {
    fn touch_activity(&self) {
        if let Ok(mut t) = self.last_activity.try_lock() {
            *t = Instant::now();
        }
    }
}

/// Run HTTP server on host:port with optional idle timeout.
pub async fn run_http_server(host: &str, port: u16, state: ServerState) -> anyhow::Result<()> {
    let idle_timeout = state.idle_timeout_secs;
    let state = Arc::new(state);

    let app = Router::new()
        .route("/", post(global_rpc_handler))
        .route("/rpc", post(global_rpc_handler))
        .route("/agent/{id}", post(agent_rpc_handler))
        .with_state(Arc::clone(&state));

    let addr = format!("{host}:{port}");
    let listener = tokio::net::TcpListener::bind(&addr).await?;
    tracing::info!("JSON-RPC HTTP server running at http://{}/", addr);

    if idle_timeout > 0 {
        let shutdown_state = Arc::clone(&state);
        let shutdown_signal = async move {
            let check_interval = std::time::Duration::from_secs(30);
            let timeout_dur = std::time::Duration::from_secs(idle_timeout);
            loop {
                tokio::time::sleep(check_interval).await;
                let elapsed = shutdown_state.last_activity.lock().await.elapsed();
                if elapsed >= timeout_dur {
                    tracing::info!(
                        "Idle timeout reached ({}s without RPC activity), shutting down",
                        idle_timeout
                    );
                    break;
                }
            }
        };
        axum::serve(listener, app)
            .with_graceful_shutdown(shutdown_signal)
            .await?;
    } else {
        axum::serve(listener, app).await?;
    }

    Ok(())
}

async fn global_rpc_handler(
    State(state): State<Arc<ServerState>>,
    headers: HeaderMap,
    Json(request): Json<Request>,
) -> impl IntoResponse {
    if let Some(ref expected) = state.token {
        let auth = headers
            .get("authorization")
            .and_then(|v| v.to_str().ok());
        if !validate_token(auth, expected) {
            let resp = make_error_response(
                request.id.clone(),
                -32000,
                "Authentication required",
                None,
            );
            return (StatusCode::UNAUTHORIZED, Json(resp));
        }
    }

    state.touch_activity();
    let response = state.global.handle(request).await;
    (StatusCode::OK, Json(response))
}

async fn agent_rpc_handler(
    State(state): State<Arc<ServerState>>,
    headers: HeaderMap,
    Path(agent_id): Path<String>,
    Json(request): Json<Request>,
) -> impl IntoResponse {
    if let Some(ref expected) = state.token {
        let auth = headers
            .get("authorization")
            .and_then(|v| v.to_str().ok());
        if !validate_token(auth, expected) {
            let resp = make_error_response(
                request.id.clone(),
                -32000,
                "Authentication required",
                None,
            );
            return (StatusCode::UNAUTHORIZED, Json(resp));
        }
    }

    state.touch_activity();
    let pool = state.pool.read().await;
    let agent = match pool.get(&agent_id) {
        Some(a) => a,
        None => {
            let resp = make_error_response(
                request.id.clone(),
                INTERNAL_ERROR,
                &format!("Agent '{}' not found", agent_id),
                None,
            );
            return (StatusCode::NOT_FOUND, Json(resp));
        }
    };

    let id = request.id.clone();
    let params = request.params.clone().unwrap_or(serde_json::json!({}));

    let resp = match request.method.as_str() {
        "send" => {
            let content = match params.get("content").and_then(|v| v.as_str()) {
                Some(c) => c,
                None => {
                    return (
                        StatusCode::OK,
                        Json(make_error_response(id, -32602, "Missing required parameter: content", None)),
                    );
                }
            };
            match agent.send_message(content).await {
                Ok(result) => make_success_response(
                    id,
                    serde_json::json!({
                        "content": result.content,
                        "tool_calls_made": result.tool_calls_made,
                        "halted_at_iteration_limit": result.halted_at_iteration_limit
                    }),
                ),
                Err(e) => make_error_response(id, INTERNAL_ERROR, &e.to_string(), None),
            }
        }
        "get_tokens" => {
            let (used, available, ratio) = agent.get_token_info().await;
            let msg_count = agent.get_message_count().await;
            make_success_response(
                id,
                serde_json::json!({
                    "used": used,
                    "available": available,
                    "usage_ratio": ratio,
                    "messages": msg_count
                }),
            )
        }
        "compact" => match agent.compact().await {
            Ok(msg) => make_success_response(id, serde_json::json!({ "status": msg })),
            Err(e) => make_error_response(id, INTERNAL_ERROR, &e.to_string(), None),
        },
        _ => make_error_response(
            id,
            -32601,
            &format!("Unknown agent method: {}", request.method),
            None,
        ),
    };

    (StatusCode::OK, Json(resp))
}
