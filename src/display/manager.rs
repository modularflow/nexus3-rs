//! Display manager — coordinates terminal output.

use crate::display::streaming::StreamingDisplay;
use crate::display::theme::Activity;

/// Manages terminal display state.
pub struct DisplayManager {
    display: StreamingDisplay,
}

impl DisplayManager {
    pub fn new() -> Self {
        Self {
            display: StreamingDisplay::new(),
        }
    }

    pub fn display(&self) -> &StreamingDisplay {
        &self.display
    }

    pub fn set_activity(&mut self, _activity: Activity) {}

    pub fn stop_live(&mut self) {}
}
