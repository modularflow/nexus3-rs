//! Token counting — estimate tokens for context budget.
//!
//! Uses a character-based heuristic (~4 chars per token for English).
//! Provides message-level estimation for the full conversation.

use crate::core::types::Message;

/// Chars-per-token heuristic. Conservative for English text.
const CHARS_PER_TOKEN: usize = 4;

/// Overhead per message (role label, formatting, etc.)
const MESSAGE_OVERHEAD: usize = 4;

/// Estimate token count for a string.
pub fn estimate_tokens(text: &str) -> usize {
    // Minimum 1 token for non-empty text
    let count = text.chars().count();
    if count == 0 {
        return 0;
    }
    (count / CHARS_PER_TOKEN).max(1)
}

/// Estimate total tokens for a list of messages.
pub fn estimate_messages_tokens(messages: &[Message]) -> usize {
    messages
        .iter()
        .map(|msg| {
            let content_tokens = estimate_tokens(&msg.content);
            let tool_tokens: usize = msg
                .tool_calls
                .iter()
                .map(|tc| {
                    estimate_tokens(&tc.name)
                        + estimate_tokens(&tc.arguments.to_string())
                })
                .sum();
            content_tokens + tool_tokens + MESSAGE_OVERHEAD
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::types::Role;

    #[test]
    fn test_estimate_tokens_empty() {
        assert_eq!(estimate_tokens(""), 0);
    }

    #[test]
    fn test_estimate_tokens_short() {
        assert_eq!(estimate_tokens("Hi"), 1);
    }

    #[test]
    fn test_estimate_tokens_standard() {
        // ~100 chars => ~25 tokens
        let text = "a".repeat(100);
        assert_eq!(estimate_tokens(&text), 25);
    }

    #[test]
    fn test_estimate_messages_tokens() {
        let messages = vec![
            Message {
                role: Role::User,
                content: "Hello, how are you?".into(),
                tool_calls: vec![],
                tool_call_id: None,
                meta: Default::default(),
            },
            Message {
                role: Role::Assistant,
                content: "I'm doing well, thank you!".into(),
                tool_calls: vec![],
                tool_call_id: None,
                meta: Default::default(),
            },
        ];
        let tokens = estimate_messages_tokens(&messages);
        assert!(tokens > 0);
        // Each message should have content tokens + overhead
        assert!(tokens >= 8); // at least 2 * MESSAGE_OVERHEAD
    }
}
