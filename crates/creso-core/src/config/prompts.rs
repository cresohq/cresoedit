//! Questions the user answered with "don't ask again": missing formatters on save, missing
//! language packs, and the watcher helper on SSH hosts.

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

    /// Whether the language pack `id` stays away: the user removed it or chose "Don't ask again".
    pub fn language_prompt_dismissed(&self, id: &str) -> bool {
        self.language_prompts_dismissed
            .iter()
            .any(|dismissed| dismissed == id)
    }

    /// Stops installing the language pack `id` on its own. Returns whether the list changed.
    pub fn dismiss_language_prompt(&mut self, id: &str) -> bool {
        remember(&mut self.language_prompts_dismissed, id)
    }

    /// Lets the language pack `id` install itself again. Returns whether the list changed.
    pub fn allow_language_prompt(&mut self, id: &str) -> bool {
        let before = self.language_prompts_dismissed.len();
        self.language_prompts_dismissed
            .retain(|dismissed| dismissed != id);
        before != self.language_prompts_dismissed.len()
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
    fn dismissed_language_packs_survive_a_restart() -> Result<(), Box<dyn std::error::Error>> {
        let old: AppConfig = toml::from_str("")?;
        assert!(old.suggest_language_packs);
        assert!(!old.language_prompt_dismissed("fish"));

        let mut config = old;
        assert!(config.dismiss_language_prompt("fish"));
        assert!(!config.dismiss_language_prompt("fish"));
        let mut loaded: AppConfig = toml::from_str(&toml::to_string(&config)?)?;
        assert!(loaded.language_prompt_dismissed("fish"));
        assert!(!loaded.language_prompt_dismissed("rust"));
        assert!(!loaded.allow_language_prompt("rust"));
        assert!(loaded.allow_language_prompt("fish"));
        assert!(!loaded.language_prompt_dismissed("fish"));
        Ok(())
    }

    #[test]
    fn declined_helpers_are_remembered_per_host() {
        let declined = |config: &AppConfig, host: &str| {
            config
                .remote_helper_declined
                .iter()
                .any(|name| name == host)
        };
        let mut config = AppConfig::default();
        assert!(!declined(&config, "devbox"));
        assert!(config.decline_remote_helper("devbox"));
        assert!(!config.decline_remote_helper("devbox"));
        assert!(declined(&config, "devbox"));
        assert!(!declined(&config, "other"));
        assert!(config.allow_remote_helper("devbox"));
        assert!(!config.allow_remote_helper("devbox"));
        assert!(!declined(&config, "devbox"));
    }
}
