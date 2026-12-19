//! Progress of an in-app CLI install, update, or login task.

/// Live progress and log lines for an in-app CLI install, update, or login task.
#[derive(Debug, Clone, Default)]
pub struct CliTaskProgress {
    pub running: bool,
    pub action_label: String,
    pub logs: Vec<String>,
    pub last_result: Option<(bool, String)>,
    pub login_profile_id: Option<String>,
}
