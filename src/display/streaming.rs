//! Streaming display — prints content deltas and tool states to terminal.

use std::io::{self, Write};
use std::sync::atomic::{AtomicBool, Ordering};

use crossterm::style::Stylize;

use crate::core::types::ToolResult;
use crate::display::theme::Theme;

/// Tool execution state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolState {
    Pending,
    Active,
    Success,
    Error,
    Halted,
    Cancelled,
}

/// Streaming display for terminal output.
pub struct StreamingDisplay {
    theme: Theme,
    content_started: AtomicBool,
}

impl StreamingDisplay {
    pub fn new() -> Self {
        Self {
            theme: Theme::default(),
            content_started: AtomicBool::new(false),
        }
    }

    /// Print a content delta (assistant text).
    pub fn print_content(&self, text: &str) {
        self.content_started.store(true, Ordering::Relaxed);
        print!("{}", text);
        let _ = io::stdout().flush();
    }

    /// Print a reasoning/thinking delta (dimmed).
    pub fn print_reasoning(&self, text: &str) {
        print!("{}", text.dark_grey());
        let _ = io::stdout().flush();
    }

    /// Print tool call started notification.
    pub fn print_tool_started(&self, name: &str) {
        if self.content_started.swap(false, Ordering::Relaxed) {
            println!();
        }
        println!("{}", format!("  ⚡ {name}").yellow());
    }

    /// Print tool call completion.
    pub fn print_tool_complete(&self, name: &str, result: &ToolResult) {
        if result.success() {
            let preview = truncate(&result.output, 120);
            if !preview.is_empty() {
                println!("{}", format!("  ✓ {name}: {preview}").dark_grey());
            } else {
                println!("{}", format!("  ✓ {name}").dark_grey());
            }
        } else {
            let preview = truncate(&result.error, 120);
            println!("{}", format!("  ✗ {name}: {preview}").red());
        }
    }

    /// Print user prompt marker.
    pub fn print_user_prompt(&self) {
        print!("{}", self.theme.user_prefix.clone().cyan());
        let _ = io::stdout().flush();
    }

    /// Print a newline after assistant response.
    pub fn finish_response(&self) {
        if self.content_started.swap(false, Ordering::Relaxed) {
            println!();
        }
        println!();
    }

    /// Print an error message.
    pub fn print_error(&self, msg: &str) {
        eprintln!("{}", format!("Error: {msg}").red());
    }

    /// Print an info message.
    pub fn print_info(&self, msg: &str) {
        println!("{}", msg.dark_grey());
    }
}

fn truncate(s: &str, max: usize) -> String {
    let first_line = s.lines().next().unwrap_or("");
    if first_line.len() > max {
        format!("{}...", &first_line[..max - 3])
    } else {
        first_line.to_string()
    }
}
