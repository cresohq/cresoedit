//! Questions the user answered with "don't ask again": missing formatters on save and the
//! watcher helper on SSH hosts.

use super::AppConfig;

/// Adds `name` to a sorted list. Returns whether the list changed.
fn remember(list: &mut Vec<String>, name: &str) -> bool {
    if list.iter().any(|entry| entry == name) {
        return false;
    }
    list.push(name.to_owned());
    list.sort();
    true
}

impl AppConfig {
    /// Whether Format on save stays quiet about `tool` missing ("Don't show again").
    pub fn formatter_prompt_dismissed(&self, tool: &str) -> bool {
        self.formatter_prompts_dismissed
            .iter()
            .any(|dismissed| dismissed == tool)
    }

    /// Stops Format on save from asking to install `tool`. Returns whether the list changed.
    pub fn dismiss_formatter_prompt(&mut self, tool: &str) -> bool {
        remember(&mut self.formatter_prompts_dismissed, tool)
    }

    /// Asks again about every missing formatter. Returns whether the list changed.
    pub fn reset_formatter_prompts(&mut self) -> bool {
        let changed = !self.formatter_prompts_dismissed.is_empty();
        self.formatter_prompts_dismissed.clear();
        changed
    }

    /// Whether the user declined installing the watcher helper on SSH `host`.
    pub fn remote_helper_declined(&self, host: &str) -> bool {
        self.remote_helper_declined
            .iter()
            .any(|declined| declined == host)
    }

    /// Remembers that the user declined the watcher helper on `host`, so CresoEdit does not ask
    /// again there. Returns whether the list changed.
    pub fn decline_remote_helper(&mut self, host: &str) -> bool {
        remember(&mut self.remote_helper_declined, host)
    }

    /// Forgets a declined helper on `host` (the user installed it after all). Returns whether
    /// the list changed.
    pub fn allow_remote_helper(&mut self, host: &str) -> bool {
        let before = self.remote_helper_declined.len();
        self.remote_helper_declined
            .retain(|declined| declined != host);
        before != self.remote_helper_declined.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn declined_helpers_are_remembered_per_host() {
        let mut config = AppConfig::default();
        assert!(!config.remote_helper_declined("devbox"));
        assert!(config.decline_remote_helper("devbox"));
        assert!(!config.decline_remote_helper("devbox"));
        assert!(config.remote_helper_declined("devbox"));
        assert!(!config.remote_helper_declined("other"));
        assert!(config.allow_remote_helper("devbox"));
        assert!(!config.allow_remote_helper("devbox"));
        assert!(!config.remote_helper_declined("devbox"));
    }
}
