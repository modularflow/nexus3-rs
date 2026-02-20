//! Input validation utilities.
//!
//! Security-sensitive validation for agent IDs, tool arguments, and URLs.

use regex::Regex;
use std::sync::LazyLock;

use crate::core::errors::NexusError;

/// Agent ID: alphanumeric + dot/underscore/hyphen, 1-63 chars.
/// Dot-prefixed (.1, .2) for temp agents.
static AGENT_ID_PATTERN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\.?[a-zA-Z0-9][a-zA-Z0-9._-]{0,61}$").unwrap());

/// Internal parameters that bypass schema validation.
static ALLOWED_INTERNAL_PARAMS: LazyLock<std::collections::HashSet<&'static str>> =
    LazyLock::new(|| ["_parallel"].into_iter().collect());

/// Validate agent ID format.
///
/// Must be 1-63 chars, alphanumeric/dot/underscore/hyphen, start with alphanumeric or dot.
pub fn validate_agent_id(agent_id: &str) -> Result<&str, NexusError> {
    if agent_id.is_empty() {
        return Err(NexusError::Validation("Agent ID cannot be empty".into()));
    }

    if agent_id == "." || agent_id == ".." {
        return Err(NexusError::Validation(format!(
            "Agent ID cannot be '{agent_id}'"
        )));
    }

    if !AGENT_ID_PATTERN.is_match(agent_id) {
        return Err(NexusError::Validation(format!(
            "Invalid agent ID '{agent_id}': must be 1-63 chars, \
             alphanumeric/dot/underscore/hyphen, start with alphanumeric or dot"
        )));
    }

    if agent_id.contains('/') || agent_id.contains('\\') {
        return Err(NexusError::Validation(format!(
            "Agent ID cannot contain path separators: {agent_id}"
        )));
    }

    Ok(agent_id)
}

/// Check if agent ID is valid without returning an error.
pub fn is_valid_agent_id(agent_id: &str) -> bool {
    validate_agent_id(agent_id).is_ok()
}

/// Validate tool arguments against a JSON Schema.
///
/// Returns only known properties plus allowed internal params.
pub fn validate_tool_arguments(
    arguments: &serde_json::Value,
    schema: &serde_json::Value,
) -> Result<serde_json::Value, NexusError> {
    // Validate against schema
    let validator = jsonschema::validator_for(schema).map_err(|e| {
        NexusError::Validation(format!("Invalid JSON schema: {e}"))
    })?;

    let errors: Vec<String> = validator
        .iter_errors(arguments)
        .map(|e| e.to_string())
        .collect();

    if !errors.is_empty() {
        return Err(NexusError::Validation(format!(
            "Invalid argument: {}",
            errors[0]
        )));
    }

    // Filter to known properties + allowed internal params
    let schema_props: std::collections::HashSet<String> = schema
        .get("properties")
        .and_then(|p| p.as_object())
        .map(|obj| obj.keys().cloned().collect())
        .unwrap_or_default();

    if let Some(obj) = arguments.as_object() {
        let filtered: serde_json::Map<String, serde_json::Value> = obj
            .iter()
            .filter(|(k, _)| schema_props.contains(k.as_str()) || ALLOWED_INTERNAL_PARAMS.contains(k.as_str()))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        Ok(serde_json::Value::Object(filtered))
    } else {
        Ok(arguments.clone())
    }
}

/// Validate a URL for SSRF protection.
///
/// Rejects private/internal IPs unless explicitly allowlisted.
pub fn validate_url(url: &str) -> Result<(), NexusError> {
    if url.is_empty() {
        return Err(NexusError::Validation("URL cannot be empty".into()));
    }

    let lower = url.to_lowercase();

    // Block file:// and other non-http schemes
    if !lower.starts_with("http://") && !lower.starts_with("https://") {
        return Err(NexusError::Validation(format!(
            "URL must use http:// or https:// scheme: {url}"
        )));
    }

    // Block common private/internal addresses (basic SSRF protection)
    let host = lower
        .trim_start_matches("http://")
        .trim_start_matches("https://")
        .split('/')
        .next()
        .unwrap_or("")
        .split(':')
        .next()
        .unwrap_or("");

    let blocked_prefixes = [
        "169.254.",  // Link-local
        "10.",       // Private class A
        "172.16.",   // Private class B (simplified)
        "192.168.",  // Private class C
    ];

    for prefix in &blocked_prefixes {
        if host.starts_with(prefix) {
            return Err(NexusError::Validation(format!(
                "URL points to private network: {url}"
            )));
        }
    }

    if host == "0.0.0.0" {
        return Err(NexusError::Validation(format!(
            "URL points to unspecified address: {url}"
        )));
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_valid_agent_ids() {
        assert!(validate_agent_id("main").is_ok());
        assert!(validate_agent_id("worker-1").is_ok());
        assert!(validate_agent_id("my_agent").is_ok());
        assert!(validate_agent_id(".1").is_ok());
        assert!(validate_agent_id(".temp").is_ok());
        assert!(validate_agent_id("agent.sub").is_ok());
    }

    #[test]
    fn test_invalid_agent_ids() {
        assert!(validate_agent_id("").is_err());
        assert!(validate_agent_id(".").is_err());
        assert!(validate_agent_id("..").is_err());
        assert!(validate_agent_id("a/b").is_err());
        assert!(validate_agent_id("a\\b").is_err());
        assert!(validate_agent_id("has space").is_err());
        assert!(validate_agent_id("-start").is_err());
        let long = "a".repeat(64);
        assert!(validate_agent_id(&long).is_err());
    }

    #[test]
    fn test_is_valid_agent_id() {
        assert!(is_valid_agent_id("main"));
        assert!(!is_valid_agent_id(""));
        assert!(!is_valid_agent_id(".."));
    }

    #[test]
    fn test_validate_url_valid() {
        assert!(validate_url("https://api.openai.com/v1").is_ok());
        assert!(validate_url("http://localhost:8765").is_ok());
        assert!(validate_url("https://openrouter.ai/api/v1").is_ok());
    }

    #[test]
    fn test_validate_url_blocked() {
        assert!(validate_url("").is_err());
        assert!(validate_url("file:///etc/passwd").is_err());
        assert!(validate_url("ftp://example.com").is_err());
        assert!(validate_url("https://169.254.169.254/metadata").is_err());
        assert!(validate_url("http://0.0.0.0:8080").is_err());
    }

    #[test]
    fn test_validate_tool_arguments() {
        let schema = serde_json::json!({
            "type": "object",
            "properties": {
                "path": {"type": "string"},
                "content": {"type": "string"}
            },
            "required": ["path"]
        });

        let valid = serde_json::json!({"path": "/tmp/test.txt", "content": "hello"});
        assert!(validate_tool_arguments(&valid, &schema).is_ok());

        let missing_required = serde_json::json!({"content": "hello"});
        assert!(validate_tool_arguments(&missing_required, &schema).is_err());
    }
}
