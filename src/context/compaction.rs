//! Context compaction — summarize old messages when budget exceeded.
//!
//! select_messages_for_compaction — choose which to summarize vs preserve.
//! build_summarize_prompt — create prompt for summarization model.
//! create_summary_message — wrap summary as system message with timestamp.

use chrono::Local;

use crate::context::token_counter::estimate_messages_tokens;
use crate::core::types::{Message, Role};

/// Messages selected for compaction (old) vs preserved (recent).
pub struct CompactionSelection {
    pub to_summarize: Vec<Message>,
    pub to_preserve: Vec<Message>,
}

/// Select which messages to summarize vs preserve.
///
/// Preserves the most recent messages (by `recent_ratio` of available tokens)
/// and marks older messages for summarization.
pub fn select_messages_for_compaction(
    messages: &[Message],
    available_tokens: usize,
    recent_ratio: f64,
) -> CompactionSelection {
    if messages.is_empty() {
        return CompactionSelection {
            to_summarize: Vec::new(),
            to_preserve: Vec::new(),
        };
    }

    let preserve_budget = (available_tokens as f64 * recent_ratio) as usize;
    let mut preserved_tokens = 0;
    let mut split_index = messages.len();

    // Walk backwards from newest messages, accumulating tokens until budget filled
    for (i, msg) in messages.iter().enumerate().rev() {
        let msg_tokens = estimate_messages_tokens(&[msg.clone()]);
        if preserved_tokens + msg_tokens > preserve_budget {
            split_index = i + 1;
            break;
        }
        preserved_tokens += msg_tokens;
        if i == 0 {
            split_index = 0;
        }
    }

    CompactionSelection {
        to_summarize: messages[..split_index].to_vec(),
        to_preserve: messages[split_index..].to_vec(),
    }
}

/// Build the prompt for the summarization model.
pub fn build_summarize_prompt(messages: &[Message], budget_tokens: usize) -> String {
    let mut conversation = String::new();
    for msg in messages {
        let role = match msg.role {
            Role::System => "System",
            Role::User => "User",
            Role::Assistant => "Assistant",
            Role::Tool => "Tool",
        };
        conversation.push_str(&format!("{role}: {}\n", msg.content));
        for tc in &msg.tool_calls {
            conversation.push_str(&format!("  [Tool call: {} ({})]\n", tc.name, tc.id));
        }
    }

    format!(
        "Summarize the following conversation history concisely. \
         Focus on key decisions, findings, and context that would be needed to \
         continue the conversation. Keep the summary under {budget_tokens} tokens.\n\n\
         CONVERSATION:\n{conversation}\n\
         SUMMARY:"
    )
}

/// Create a summary message with timestamp.
pub fn create_summary_message(summary: &str) -> Message {
    let now = Local::now();
    let content = format!(
        "[CONTEXT SUMMARY - Generated: {}]\n\n{}",
        now.format("%Y-%m-%d %H:%M"),
        summary
    );
    Message {
        role: Role::System,
        content,
        tool_calls: Vec::new(),
        tool_call_id: None,
        meta: Default::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_messages(n: usize) -> Vec<Message> {
        (0..n)
            .map(|i| Message {
                role: if i % 2 == 0 { Role::User } else { Role::Assistant },
                content: format!("Message {i} with some content to take up space."),
                tool_calls: vec![],
                tool_call_id: None,
                meta: Default::default(),
            })
            .collect()
    }

    #[test]
    fn test_select_empty() {
        let sel = select_messages_for_compaction(&[], 10000, 0.25);
        assert!(sel.to_summarize.is_empty());
        assert!(sel.to_preserve.is_empty());
    }

    #[test]
    fn test_select_preserves_recent() {
        let messages = make_messages(10);
        let sel = select_messages_for_compaction(&messages, 10000, 0.5);
        // Should have some preserved and some to summarize
        assert!(!sel.to_preserve.is_empty());
        // Total should equal original count
        assert_eq!(
            sel.to_summarize.len() + sel.to_preserve.len(),
            messages.len()
        );
    }

    #[test]
    fn test_build_summarize_prompt() {
        let messages = make_messages(3);
        let prompt = build_summarize_prompt(&messages, 500);
        assert!(prompt.contains("Summarize"));
        assert!(prompt.contains("Message 0"));
        assert!(prompt.contains("500 tokens"));
    }

    #[test]
    fn test_create_summary_message() {
        let msg = create_summary_message("This is a summary.");
        assert_eq!(msg.role, Role::System);
        assert!(msg.content.contains("CONTEXT SUMMARY"));
        assert!(msg.content.contains("This is a summary."));
    }
}
