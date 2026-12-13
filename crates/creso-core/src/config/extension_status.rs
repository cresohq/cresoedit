//! Extension status items hidden per project.

use super::AppConfig;

/// The status item of the GitHub Stars extension, which older versions hid in
/// `github_stars_hidden`.
const GITHUB_STARS_ITEM: &str = "creso.github-stars/stars";

impl AppConfig {
    /// Whether the user hid status item `item` (`extension/view`) in project `root`.
    #[must_use]
    pub fn extension_status_hidden(&self, root: &str, item: &str) -> bool {
        self.extension_status_hidden
            .get(root)
            .is_some_and(|items| items.contains(item))
    }

    /// Shows or hides status item `item` in project `root`.
    pub fn set_extension_status_hidden(&mut self, root: &str, item: &str, hidden: bool) {
        if hidden {
            self.extension_status_hidden
                .entry(root.to_owned())
                .or_default()
                .insert(item.to_owned());
        } else if let Some(items) = self.extension_status_hidden.get_mut(root) {
            items.remove(item);
            if items.is_empty() {
                self.extension_status_hidden.remove(root);
            }
        }
    }

    /// Moves values of older keys to their current place. Runs after every load.
    pub fn migrate_legacy_values(&mut self) {
        for root in std::mem::take(&mut self.github_stars_hidden) {
            self.set_extension_status_hidden(&root, GITHUB_STARS_ITEM, true);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::AppConfig;

    #[test]
    fn hides_items_per_project() {
        let mut config = AppConfig::default();
        config.set_extension_status_hidden("/a", "x.y/stars", true);
        assert!(config.extension_status_hidden("/a", "x.y/stars"));
        assert!(!config.extension_status_hidden("/b", "x.y/stars"));
        config.set_extension_status_hidden("/a", "x.y/stars", false);
        assert!(config.extension_status_hidden.is_empty());
    }

    #[test]
    fn moves_hidden_github_stars_badges() -> Result<(), toml::de::Error> {
        let mut config: AppConfig = toml::from_str("github_stars_hidden = [\"/Users/ada/app\"]")?;
        config.migrate_legacy_values();
        assert!(config.extension_status_hidden("/Users/ada/app", "creso.github-stars/stars"));
        assert!(config.github_stars_hidden.is_empty());
        Ok(())
    }
}
