//! Theme — colors and prefixes for terminal output.

use crossterm::style::Color;

/// Activity state for display.
#[derive(Debug, Clone)]
pub enum Activity {
    Idle,
    Thinking,
    Streaming,
    CallingTool { name: String },
    ToolComplete { name: String, success: bool },
}

/// Theme colors and prefixes.
pub struct Theme {
    pub user_color: Color,
    pub assistant_color: Color,
    pub tool_color: Color,
    pub error_color: Color,
    pub dim_color: Color,
    pub thinking_color: Color,
    pub user_prefix: String,
    pub assistant_prefix: String,
}

impl Default for Theme {
    fn default() -> Self {
        Self {
            user_color: Color::Cyan,
            assistant_color: Color::White,
            tool_color: Color::Yellow,
            error_color: Color::Red,
            dim_color: Color::DarkGrey,
            thinking_color: Color::DarkGrey,
            user_prefix: "❯ ".into(),
            assistant_prefix: String::new(),
        }
    }
}
