//! Error types for NEXUS3.
//!
//! NexusError hierarchy - base for framework errors.
//! PathSecurityError - path validation failures.
//! sanitize_error_for_agent - strip sensitive data before exposing to LLM.

use thiserror::Error;

#[derive(Error, Debug)]
pub enum NexusError {
    #[error("{0}")]
    Generic(String),

    #[error("Path security violation: {0}")]
    PathSecurity(String),

    #[error("Configuration error: {0}")]
    Config(String),

    #[error("Provider error: {0}")]
    Provider(String),

    #[error("Validation error: {0}")]
    Validation(String),

    #[error("Session error: {0}")]
    Session(String),

    #[error("RPC error: {0}")]
    Rpc(String),

    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),

    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),
}

/// Convenience alias for NexusError results.
pub type NexusResult<T> = Result<T, NexusError>;

/// Strip sensitive data from error message before sending to agent.
/// TODO: Implement - redact paths, env vars, tokens, etc.
pub fn sanitize_error_for_agent(err: &NexusError) -> String {
    err.to_string()
}
