//! JSON-RPC 2.0 over HTTP.
//!
//! Types, protocol, dispatchers, HTTP server, agent pool, auth.

pub mod auth;
pub mod dispatcher;
pub mod global_dispatcher;
pub mod http;
pub mod pool;
pub mod protocol;
pub mod types;

pub use global_dispatcher::GlobalDispatcher;
pub use http::{run_http_server, ServerState};
pub use pool::AgentPool;
pub use protocol::*;
pub use types::*;
