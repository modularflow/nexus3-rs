//! Per-agent RPC dispatcher.
//!
//! Handles: send, cancel, compact, get_tokens, get_context, get_messages, shutdown.
//! Routes to Session, ContextManager.

use crate::rpc::types::{Request, Response};

/// Per-agent RPC handler.
/// TODO: Implement - dispatch method to Session methods.
pub struct Dispatcher {
    pub agent_id: String,
}

impl Dispatcher {
    pub fn new(agent_id: String) -> Self {
        Self { agent_id }
    }

    /// Handle agent-scoped RPC method.
    pub async fn handle(&self, request: Request) -> Response {
        let _ = request;
        crate::rpc::protocol::make_error_response(
            None,
            crate::rpc::protocol::METHOD_NOT_FOUND,
            "Dispatcher::handle not yet implemented",
            None,
        )
    }
}
