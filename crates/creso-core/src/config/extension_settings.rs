//! Values of extension settings (`[[settings]]` in an extension manifest) the user changed under
//! Settings → Extensions. Secrets are never stored here.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Values of one extension by setting id.
pub type ExtensionValues = BTreeMap<String, Value>;

/// Stored extension setting values: global ones per extension id, and overrides per project
/// folder and extension id. Values the user never changed are not stored.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ExtensionSettings {
    /// Global values by extension id.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub global: BTreeMap<String, ExtensionValues>,
    /// Project overrides by project folder, then extension id.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub projects: BTreeMap<String, BTreeMap<String, ExtensionValues>>,
    /// MCP servers (`[[mcp_servers]]`) the user turned on, by extension id. Off by default.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub mcp_servers: BTreeMap<String, BTreeSet<String>>,
}

impl ExtensionSettings {
    /// Whether nothing is stored.
    pub fn is_empty(&self) -> bool {
        self.global.is_empty() && self.projects.is_empty() && self.mcp_servers.is_empty()
    }

    /// Whether the user turned on MCP server `server` of `extension`.
    pub fn mcp_enabled(&self, extension: &str, server: &str) -> bool {
        self.mcp_servers
            .get(extension)
            .is_some_and(|servers| servers.contains(server))
    }

    /// Turns MCP server `server` of `extension` on or off.
    pub fn set_mcp_enabled(&mut self, extension: &str, server: &str, enabled: bool) {
        let mut servers = self.mcp_servers.remove(extension).unwrap_or_default();
        if enabled {
            servers.insert(server.to_owned());
        } else {
            servers.remove(server);
        }
        if !servers.is_empty() {
            self.mcp_servers.insert(extension.to_owned(), servers);
        }
    }

    /// Global values of `extension`.
    pub fn global(&self, extension: &str) -> Option<&ExtensionValues> {
        self.global.get(extension)
    }

    /// Overrides of `extension` in project `root`.
    pub fn project(&self, root: &str, extension: &str) -> Option<&ExtensionValues> {
        self.projects.get(root)?.get(extension)
    }

    /// Sets (`Some`) or resets (`None`) the global value of `setting`.
    pub fn set_global(&mut self, extension: &str, setting: &str, value: Option<Value>) {
        set(&mut self.global, extension, setting, value);
    }

    /// Sets (`Some`) or resets (`None`) the override of `setting` in project `root`.
    pub fn set_project(
        &mut self,
        root: &str,
        extension: &str,
        setting: &str,
        value: Option<Value>,
    ) {
        let mut projects = self.projects.remove(root).unwrap_or_default();
        set(&mut projects, extension, setting, value);
        if !projects.is_empty() {
            self.projects.insert(root.to_owned(), projects);
        }
    }

    /// Forgets every value of `extension`, after it was removed.
    pub fn remove_extension(&mut self, extension: &str) {
        self.global.remove(extension);
        self.mcp_servers.remove(extension);
        self.projects.retain(|_, extensions| {
            extensions.remove(extension);
            !extensions.is_empty()
        });
    }
}

fn set(
    map: &mut BTreeMap<String, ExtensionValues>,
    extension: &str,
    setting: &str,
    value: Option<Value>,
) {
    let mut values = map.remove(extension).unwrap_or_default();
    match value {
        Some(value) => {
            values.insert(setting.to_owned(), value);
        }
        None => {
            values.remove(setting);
        }
    }
    if !values.is_empty() {
        map.insert(extension.to_owned(), values);
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::ExtensionSettings;
    use crate::AppConfig;

    #[test]
    fn values_are_set_reset_and_removed_without_empty_tables() {
        let mut settings = ExtensionSettings::default();
        settings.set_global("a.b", "limit", Some(json!(3)));
        settings.set_project("/p", "a.b", "limit", Some(json!(5)));
        settings.set_project("/p", "c.d", "mode", Some(json!("fast")));
        assert_eq!(
            settings.global("a.b").and_then(|v| v.get("limit")),
            Some(&json!(3))
        );
        assert_eq!(
            settings.project("/p", "a.b").and_then(|v| v.get("limit")),
            Some(&json!(5))
        );
        settings.set_project("/p", "c.d", "mode", None);
        assert!(settings.project("/p", "c.d").is_none());
        settings.remove_extension("a.b");
        assert!(settings.is_empty());
    }

    #[test]
    fn mcp_servers_start_off_and_are_forgotten_with_the_extension() {
        let mut settings = ExtensionSettings::default();
        assert!(!settings.mcp_enabled("a.b", "notes"));
        settings.set_mcp_enabled("a.b", "notes", true);
        assert!(settings.mcp_enabled("a.b", "notes") && !settings.is_empty());
        settings.set_mcp_enabled("a.b", "notes", false);
        assert!(settings.is_empty());
        settings.set_mcp_enabled("a.b", "notes", true);
        settings.remove_extension("a.b");
        assert!(settings.is_empty());
    }

    #[test]
    fn values_survive_a_config_save() -> Result<(), Box<dyn std::error::Error>> {
        let mut config = AppConfig::default();
        config
            .extension_settings
            .set_global("a.b", "on", Some(json!(true)));
        config
            .extension_settings
            .set_global("a.b", "limit", Some(json!(12)));
        config
            .extension_settings
            .set_global("a.b", "name", Some(json!("x y")));
        config
            .extension_settings
            .set_project("/Users/ada/app", "a.b", "limit", Some(json!(2)));
        config
            .extension_settings
            .set_mcp_enabled("a.b", "notes", true);
        let text = config.render_toml()?;
        let loaded: AppConfig = toml::from_str(&text)?;
        assert_eq!(loaded.extension_settings, config.extension_settings);
        assert!(
            !AppConfig::default()
                .render_toml()?
                .contains("extension_settings")
        );
        Ok(())
    }
}
