//! RPC authentication — token management and validation.
//!
//! discover_rpc_token — read from ~/.nexus3/rpc.token or rpc-{port}.token.
//! generate_token — create a new random token.
//! `validate_token` — check `Authorization: Bearer <token>`.

use crate::config::loader::nexus_dir;

/// Generate a random hex token for RPC authentication.
pub fn generate_token() -> String {
    uuid::Uuid::new_v4().to_string()
}

/// Discover RPC token from config directory.
/// Checks rpc-{port}.token first, then rpc.token.
pub fn discover_rpc_token(port: Option<u16>) -> Option<String> {
    let dir = nexus_dir();

    // Port-specific token first
    if let Some(port) = port {
        let path = dir.join(format!("rpc-{port}.token"));
        if let Ok(token) = std::fs::read_to_string(&path) {
            let token = token.trim().to_string();
            if !token.is_empty() {
                return Some(token);
            }
        }
    }

    // Default token
    let path = dir.join("rpc.token");
    std::fs::read_to_string(path)
        .ok()
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
}

/// Save RPC token to disk.
pub fn save_rpc_token(token: &str, port: Option<u16>) -> anyhow::Result<()> {
    let dir = nexus_dir();
    std::fs::create_dir_all(&dir)?;

    let path = match port {
        Some(p) => dir.join(format!("rpc-{p}.token")),
        None => dir.join("rpc.token"),
    };
    std::fs::write(path, token)?;
    Ok(())
}

/// Validate a request's Authorization header against the expected token.
pub fn validate_token(auth_header: Option<&str>, expected: &str) -> bool {
    match auth_header {
        Some(header) => {
            if let Some(token) = header.strip_prefix("Bearer ") {
                token.trim() == expected
            } else {
                false
            }
        }
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_generate_token() {
        let t1 = generate_token();
        let t2 = generate_token();
        assert_ne!(t1, t2);
        assert!(!t1.is_empty());
    }

    #[test]
    fn test_validate_token() {
        assert!(validate_token(Some("Bearer my-secret"), "my-secret"));
        assert!(!validate_token(Some("Bearer wrong"), "my-secret"));
        assert!(!validate_token(None, "my-secret"));
        assert!(!validate_token(Some("Basic my-secret"), "my-secret"));
    }
}
