//! JSON-RPC protocol - parse, serialize, error codes.
//!
//! Standard error codes: -32700 parse, -32600 invalid request, -32601 method not found,
//! -32602 invalid params, -32603 internal.

use crate::rpc::types::{Id, JsonRpcError, Request, Response};

/// Parse error - invalid JSON.
pub const PARSE_ERROR: i32 = -32700;
/// Invalid request - malformed.
pub const INVALID_REQUEST: i32 = -32600;
/// Method not found.
pub const METHOD_NOT_FOUND: i32 = -32601;
/// Invalid params.
pub const INVALID_PARAMS: i32 = -32602;
/// Internal error.
pub const INTERNAL_ERROR: i32 = -32603;

/// Parse JSON-RPC request from string.
pub fn parse_request(line: &str) -> anyhow::Result<Request> {
    serde_json::from_str(line).map_err(Into::into)
}

/// Serialize JSON-RPC response to string.
pub fn serialize_response(response: &Response) -> anyhow::Result<String> {
    serde_json::to_string(response).map_err(Into::into)
}

/// Create error response.
pub fn make_error_response(id: Option<Id>, code: i32, message: &str, data: Option<serde_json::Value>) -> Response {
    Response {
        jsonrpc: "2.0".into(),
        id,
        result: None,
        error: Some(JsonRpcError {
            code,
            message: message.to_string(),
            data,
        }),
    }
}

/// Create success response.
pub fn make_success_response(id: Option<Id>, result: serde_json::Value) -> Response {
    Response {
        jsonrpc: "2.0".into(),
        id,
        result: Some(result),
        error: None,
    }
}
