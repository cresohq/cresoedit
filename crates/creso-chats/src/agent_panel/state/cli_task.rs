//! Progress of an in-app CLI install, update, or login task.

use crate::words::ChatText;

/// Live progress and log lines for an in-app CLI install, update, or login task.
#[derive(Debug, Clone, Default)]
pub struct CliTaskProgress {
    pub running: bool,
    /// What runs, or ran last.
    pub action: Option<ChatText>,
    pub logs: Vec<String>,
    pub last_result: Option<(bool, String)>,
    pub login_profile_id: Option<String>,
}

impl CliTaskProgress {
    /// The label of what runs, in the words of the reader.
    #[must_use]
    pub fn action_label(&self) -> String {
        self.action
            .as_ref()
            .map_or_else(String::new, ChatText::text)
    }
}
