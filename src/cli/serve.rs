//! Headless server mode (--serve).
//!
//! Starts the HTTP server without REPL. Requires NEXUS_DEV=1.

use std::sync::Arc;

use tokio::sync::RwLock;

use crate::config::schema::Config;
use crate::rpc::global_dispatcher::GlobalDispatcher;
use crate::rpc::http::{run_http_server, ServerState};
use crate::rpc::pool::AgentPool;
use crate::rpc::auth::{generate_token, save_rpc_token};

/// Run the headless HTTP server.
pub async fn run_serve(config: Config, port: u16) -> anyhow::Result<()> {
    // Require NEXUS_DEV=1
    if std::env::var("NEXUS_DEV").unwrap_or_default() != "1" {
        anyhow::bail!("--serve requires NEXUS_DEV=1 (prevents unattended servers in production)");
    }

    let pool = Arc::new(RwLock::new(AgentPool::new(config.clone())));
    let global = GlobalDispatcher::new(Arc::clone(&pool));

    // Generate and save token
    let token = generate_token();
    if let Err(e) = save_rpc_token(&token, Some(port)) {
        tracing::warn!("Could not save RPC token: {e}");
    }

    let host = &config.server.host;
    eprintln!("nexus3-rs server starting on {host}:{port}");
    eprintln!("Token: {token}");

    let idle_timeout_secs = config.server.idle_timeout_secs;
    let state = ServerState {
        global,
        pool,
        token: Some(token),
        last_activity: tokio::sync::Mutex::new(std::time::Instant::now()),
        idle_timeout_secs,
    };

    run_http_server(host, port, state).await
}
