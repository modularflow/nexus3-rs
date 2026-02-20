//! Secrets redaction.
//!
//! Detects and redacts sensitive information (API keys, tokens, passwords)
//! before sending to external services like summarization LLMs.

use regex::Regex;
use std::sync::LazyLock;

const REDACTED: &str = "[REDACTED]";

struct SecretPattern {
    pattern: Regex,
    replacement: &'static str,
}

static SECRET_PATTERNS: LazyLock<Vec<SecretPattern>> = LazyLock::new(|| {
    vec![
        // OpenAI API keys: sk-... (48+ chars)
        SecretPattern {
            pattern: Regex::new(r"\b(sk-[A-Za-z0-9]{20,})\b").unwrap(),
            replacement: REDACTED,
        },
        // Anthropic API keys: sk-ant-...
        SecretPattern {
            pattern: Regex::new(r"\b(sk-ant-[A-Za-z0-9\-_]{20,})\b").unwrap(),
            replacement: REDACTED,
        },
        // GitHub tokens: ghp_, gho_, ghu_, ghs_, ghr_
        SecretPattern {
            pattern: Regex::new(r"\b(gh[pousr]_[A-Za-z0-9]{36,})\b").unwrap(),
            replacement: REDACTED,
        },
        // AWS Access Key ID: AKIA...
        SecretPattern {
            pattern: Regex::new(r"\b(AKIA[0-9A-Z]{16})\b").unwrap(),
            replacement: REDACTED,
        },
        // AWS Secret Access Key
        SecretPattern {
            pattern: Regex::new(
                r#"(?i)((?:aws_)?secret_access_key[\s]*[=:][\s]*["']?)([A-Za-z0-9+/]{20,})"#,
            )
            .unwrap(),
            replacement: "${1}[REDACTED]",
        },
        // Bearer tokens in Authorization headers
        SecretPattern {
            pattern: Regex::new(r"(?i)(Authorization:\s*Bearer\s+)([A-Za-z0-9\-_.]+)").unwrap(),
            replacement: "${1}[REDACTED]",
        },
        // Generic API key patterns
        SecretPattern {
            pattern: Regex::new(
                r#"(?i)((?:api[_\-]?key|apikey)[\s]*[=:][\s]*["']?)([A-Za-z0-9\-_]{20,})"#,
            )
            .unwrap(),
            replacement: "${1}[REDACTED]",
        },
        // Password assignments
        SecretPattern {
            pattern: Regex::new(
                r#"(?i)(["']?(?:password|passwd|pwd)["']?[\s]*[=:][\s]*["']?)([^\s"',;\}]+)"#,
            )
            .unwrap(),
            replacement: "${1}[REDACTED]",
        },
        // Passwords in URLs: user:password@host
        SecretPattern {
            pattern: Regex::new(r"(://[^:]+:)([^@]+)(@)").unwrap(),
            replacement: "${1}[REDACTED]${3}",
        },
        // Private key blocks
        SecretPattern {
            pattern: Regex::new(
                r"(-----BEGIN\s+(?:RSA\s+)?(?:EC\s+)?(?:OPENSSH\s+)?PRIVATE\s+KEY-----)([\s\S]*?)(-----END\s+(?:RSA\s+)?(?:EC\s+)?(?:OPENSSH\s+)?PRIVATE\s+KEY-----)",
            )
            .unwrap(),
            replacement: "${1}\n[REDACTED]\n${3}",
        },
        // Database connection strings with credentials
        SecretPattern {
            pattern: Regex::new(
                r"(?i)((?:postgres(?:ql)?|mysql|mongodb(?:\+srv)?|redis|amqp)://)([^:]+):([^@]+)@",
            )
            .unwrap(),
            replacement: "${1}${2}:[REDACTED]@",
        },
        // JWT tokens
        SecretPattern {
            pattern: Regex::new(r"\b(eyJ[A-Za-z0-9\-_]+\.eyJ[A-Za-z0-9\-_]+\.[A-Za-z0-9\-_]+)\b")
                .unwrap(),
            replacement: REDACTED,
        },
        // NEXUS3 RPC tokens: nxk_...
        SecretPattern {
            pattern: Regex::new(r"\b(nxk_[A-Za-z0-9\-_/]{40,})\b").unwrap(),
            replacement: REDACTED,
        },
    ]
});

/// Redact secrets from a text string.
pub fn redact_secrets(text: &str) -> String {
    let mut result = text.to_string();
    for sp in SECRET_PATTERNS.iter() {
        result = sp.pattern.replace_all(&result, sp.replacement).to_string();
    }
    result
}

/// Recursively redact secrets from a JSON value.
pub fn redact_value(value: &serde_json::Value) -> serde_json::Value {
    match value {
        serde_json::Value::String(s) => serde_json::Value::String(redact_secrets(s)),
        serde_json::Value::Object(map) => {
            let redacted: serde_json::Map<String, serde_json::Value> = map
                .iter()
                .map(|(k, v)| (k.clone(), redact_value(v)))
                .collect();
            serde_json::Value::Object(redacted)
        }
        serde_json::Value::Array(arr) => {
            serde_json::Value::Array(arr.iter().map(redact_value).collect())
        }
        other => other.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_redact_openai_key() {
        let input = "My key is sk-abcdefghijklmnopqrstuvwxyz1234567890ABCDEFGHIJ";
        let result = redact_secrets(input);
        assert!(result.contains(REDACTED));
        assert!(!result.contains("sk-abcdefg"));
    }

    #[test]
    fn test_redact_anthropic_key() {
        let input = "key: sk-ant-abcdefghijklmnopqrstuvwxyz12";
        let result = redact_secrets(input);
        assert!(result.contains(REDACTED));
    }

    #[test]
    fn test_redact_github_token() {
        let input = "token: ghp_ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmn";
        let result = redact_secrets(input);
        assert!(result.contains(REDACTED));
    }

    #[test]
    fn test_redact_bearer() {
        let input = "Authorization: Bearer my-secret-token-abcdef123456";
        let result = redact_secrets(input);
        assert!(result.contains(REDACTED));
        assert!(result.contains("Authorization: Bearer"));
    }

    #[test]
    fn test_redact_password_in_url() {
        let input = "postgres://admin:secretpass@db.host:5432/mydb";
        let result = redact_secrets(input);
        assert!(result.contains(REDACTED));
        assert!(!result.contains("secretpass"));
        assert!(result.contains("admin"));
    }

    #[test]
    fn test_redact_api_key() {
        let input = "api_key=abcdefghijklmnopqrstuvwxyz12345";
        let result = redact_secrets(input);
        assert!(result.contains(REDACTED));
        assert!(result.contains("api_key="));
    }

    #[test]
    fn test_redact_jwt() {
        let input = "token: eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.abc123def456";
        let result = redact_secrets(input);
        assert!(result.contains(REDACTED));
    }

    #[test]
    fn test_no_false_positives() {
        let input = "Hello world. Normal text without secrets.";
        assert_eq!(redact_secrets(input), input);
    }

    #[test]
    fn test_redact_value_recursive() {
        let value = serde_json::json!({
            "key": "sk-abcdefghijklmnopqrstuvwxyz1234567890ABCDEFGHIJ",
            "nested": {
                "url": "postgres://admin:secret@host/db"
            },
            "items": ["normal", "sk-ant-testkey12345678901234567890ab"],
            "number": 42
        });
        let redacted = redact_value(&value);
        let s = serde_json::to_string(&redacted).unwrap();
        assert!(s.contains(REDACTED));
        assert!(!s.contains("sk-abcdefg"));
        assert!(s.contains("\"number\":42"));
        assert!(s.contains("\"normal\""));
    }
}
