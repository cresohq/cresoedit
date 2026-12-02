//! Persistent multi-account profile store and binary overrides (`agents.json`).
//!
//! Format version [`SCHEMA_VERSION`] is required. Corrupt or unsupported files are backed up and
//! replaced with defaults.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use tracing::warn;

use crate::{ALL_PROVIDERS, AccountProfile, AgentError, ApprovalMode, ProviderId};

/// Filename stored inside CresoEdit's platform config directory.
const AGENTS_CONFIG_FILE: &str = "agents.json";

/// Current `agents.json` schema. Bump only for breaking field changes after 1.0.
pub const SCHEMA_VERSION: u32 = 1;

/// Last-used agent choices scoped to a single workspace root.
///
/// Missing fields fall back to the corresponding global values on
/// [`AgentProfilesConfig`] so existing installs keep working until a project
/// records its first override.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct WorkspaceAgentPrefs {
    /// Workspace override for tool approval policy; `None` inherits the global default.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub approval_mode: Option<ApprovalMode>,
    /// Last selected model identifier per provider for this workspace.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub preferred_models: BTreeMap<ProviderId, String>,
    /// Last selected non-model config values per provider for this workspace.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub preferred_config: BTreeMap<ProviderId, BTreeMap<String, String>>,
}

/// Persistent configuration for CLI binary overrides and multi-account profiles.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AgentProfilesConfig {
    /// Format version. Must equal [`SCHEMA_VERSION`].
    pub schema_version: u32,
    /// Optional user-specified binary overrides per provider.
    pub custom_binaries: BTreeMap<ProviderId, PathBuf>,
    /// All known account profiles across providers.
    pub profiles: Vec<AccountProfile>,
    /// Currently selected profile ID per provider.
    pub active_profiles: BTreeMap<ProviderId, String>,
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    disabled_providers: BTreeSet<ProviderId>,
    /// Preferred provider when spawning a new agent tab.
    pub default_provider: ProviderId,
    /// Global default approval mode (`Ask` or `AutoApprove`).
    ///
    /// Used as the fallback for workspaces that have not set their own mode yet.
    pub approval_mode: ApprovalMode,
    /// Whether Codex `workspace-write` sessions get outbound network (git push, crates.io, …).
    ///
    /// Defaults to `true` so everyday agent workflows work without editing `~/.codex/config.toml`.
    #[serde(default = "default_codex_network_access")]
    pub codex_network_access: bool,
    /// Last selected model identifier per provider (fallback for workspaces without overrides).
    pub preferred_models: BTreeMap<ProviderId, String>,
    /// Last selected non-model config values per provider (fallback for workspaces without overrides).
    ///
    /// Applied only when starting a brand-new chat; existing chats keep their own values.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub preferred_config: BTreeMap<ProviderId, BTreeMap<String, String>>,
    /// Per-workspace last-used model / config / approval overrides, keyed by canonical cwd.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub workspace_prefs: BTreeMap<String, WorkspaceAgentPrefs>,
}

const fn default_codex_network_access() -> bool {
    true
}

impl Default for AgentProfilesConfig {
    fn default() -> Self {
        let mut config = Self {
            schema_version: SCHEMA_VERSION,
            custom_binaries: BTreeMap::new(),
            profiles: Vec::new(),
            active_profiles: BTreeMap::new(),
            disabled_providers: BTreeSet::new(),
            default_provider: ProviderId::Antigravity,
            approval_mode: ApprovalMode::Ask,
            codex_network_access: default_codex_network_access(),
            preferred_models: BTreeMap::new(),
            preferred_config: BTreeMap::new(),
            workspace_prefs: BTreeMap::new(),
        };
        config.ensure_defaults();
        config
    }
}

impl AgentProfilesConfig {
    /// Returns the default platform config path (`~/Library/Application Support/cresoedit/agents.json` on macOS).
    pub fn default_path() -> PathBuf {
        dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("cresoedit")
            .join(AGENTS_CONFIG_FILE)
    }

    /// Returns the base directory where isolated per-profile CLI config folders are created.
    pub fn default_profiles_root() -> PathBuf {
        dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("cresoedit")
            .join("agent-profiles")
    }

    /// Loads configuration from `path`, falling back cleanly to defaults if missing or unreadable.
    pub fn load_from(path: &Path) -> Self {
        let mut config = fs::read_to_string(path).map_or_else(
            |_| Self::default(),
            |raw| match Self::parse(&raw) {
                Ok(config) => config,
                Err(err) => {
                    if let Err(backup_err) =
                        preserve_unreadable(path, raw.as_bytes(), "agents-recovery")
                    {
                        warn!(
                            path = %path.display(),
                            ?backup_err,
                            "Failed to preserve unreadable agents.json"
                        );
                    }
                    warn!(
                        path = %path.display(),
                        error = %err,
                        "Failed to parse agents.json; using defaults"
                    );
                    Self::default()
                }
            },
        );
        config.ensure_defaults();
        config
    }

    fn parse(raw: &str) -> Result<Self, AgentError> {
        let config: Self = serde_json::from_str(raw)?;
        if config.schema_version != SCHEMA_VERSION {
            return Err(AgentError::UnsupportedSchema {
                found: config.schema_version,
                expected: SCHEMA_VERSION,
            });
        }
        Ok(config)
    }

    /// Loads configuration from the platform default path.
    pub fn load_default() -> Self {
        Self::load_from(&Self::default_path())
    }

    /// Persists the configuration atomically to `path`.
    ///
    /// # Errors
    ///
    /// Returns [`AgentError::Io`] or [`AgentError::Json`] if writing fails.
    pub fn save_to(&self, path: &Path) -> Result<(), AgentError> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut normalized = self.clone();
        normalized.schema_version = SCHEMA_VERSION;
        let serialized = serde_json::to_string_pretty(&normalized)?;
        let temp_path = path.with_extension("json.tmp");
        fs::write(&temp_path, serialized)?;
        fs::rename(&temp_path, path)?;
        Ok(())
    }

    /// Persists the configuration to the platform default path.
    ///
    /// # Errors
    ///
    /// Returns [`AgentError`] if writing fails.
    pub fn save_default(&self) -> Result<(), AgentError> {
        self.save_to(&Self::default_path())
    }

    /// Ensures every built-in provider has at least one default profile and a valid active pointer.
    pub fn ensure_defaults(&mut self) {
        for provider in ALL_PROVIDERS {
            let default_id = default_profile_id(provider);
            if !self
                .profiles
                .iter()
                .any(|p| p.provider == provider && p.is_default)
            {
                self.profiles.push(AccountProfile {
                    id: default_id.clone(),
                    provider,
                    label: String::from("Default"),
                    account_hint: None,
                    config_dir: None,
                    is_default: true,
                });
            }

            let active_valid = self
                .active_profiles
                .get(&provider)
                .is_some_and(|active_id| {
                    self.profiles
                        .iter()
                        .any(|p| p.provider == provider && p.id == *active_id)
                });
            if !active_valid {
                let fallback = self
                    .profiles
                    .iter()
                    .find(|p| p.provider == provider && p.is_default)
                    .map_or(default_id, |p| p.id.clone());
                self.active_profiles.insert(provider, fallback);
            }
        }
    }

    /// Whether the provider is available for creating and displaying chats.
    pub fn is_provider_enabled(&self, provider: ProviderId) -> bool {
        !self.disabled_providers.contains(&provider)
    }

    /// Changes whether the provider is available for chats, returning whether it changed.
    pub fn set_provider_enabled(&mut self, provider: ProviderId, enabled: bool) -> bool {
        if enabled {
            self.disabled_providers.remove(&provider)
        } else {
            self.disabled_providers.insert(provider)
        }
    }

    /// Iterates enabled providers in the order used by the agent switchers.
    pub fn enabled_providers(&self) -> impl Iterator<Item = ProviderId> + '_ {
        ALL_PROVIDERS
            .into_iter()
            .filter(|&provider| self.is_provider_enabled(provider))
    }

    /// Lists all profiles configured for a provider.
    pub fn profiles_for(&self, provider: ProviderId) -> Vec<&AccountProfile> {
        self.profiles
            .iter()
            .filter(|p| p.provider == provider)
            .collect()
    }

    /// Returns the currently active profile for `provider`.
    pub fn active_profile(&self, provider: ProviderId) -> Option<&AccountProfile> {
        let active_id = self.active_profiles.get(&provider)?;
        self.profiles
            .iter()
            .find(|p| p.provider == provider && p.id == *active_id)
    }

    /// Finds a specific profile by ID.
    pub fn profile_by_id(&self, profile_id: &str) -> Option<&AccountProfile> {
        self.profiles.iter().find(|p| p.id == profile_id)
    }

    /// Creates a new isolated multi-account profile for providers that support `CODEX_HOME` or
    /// `CURSOR_CONFIG_DIR`.
    ///
    /// # Errors
    ///
    /// Returns [`AgentError::Unsupported`] for single-account providers (Antigravity) or
    /// [`AgentError::InvalidProfile`] when the label is empty.
    pub fn add_isolated_profile(
        &mut self,
        provider: ProviderId,
        label: &str,
        profiles_root: &Path,
    ) -> Result<AccountProfile, AgentError> {
        if !provider.supports_isolated_profiles() {
            return Err(AgentError::Unsupported(format!(
                "{} uses the system keyring; use Switch Account instead",
                provider.display_name()
            )));
        }

        let trimmed = label.trim();
        if trimmed.is_empty() {
            return Err(AgentError::InvalidProfile(String::from(
                "profile name cannot be empty",
            )));
        }

        let slug = sanitize_slug(trimmed);
        let mut candidate_id = format!("{}-{slug}", provider.as_str());
        let mut suffix = 2_u32;
        while self.profiles.iter().any(|p| p.id == candidate_id) {
            candidate_id = format!("{}-{slug}-{suffix}", provider.as_str());
            suffix = suffix.saturating_add(1);
        }

        let config_dir = profiles_root.join(provider.as_str()).join(&candidate_id);
        fs::create_dir_all(&config_dir)?;
        if provider == ProviderId::Codex {
            seed_codex_profile_network_config(&config_dir, self.codex_network_access)?;
        }

        let profile = AccountProfile {
            id: candidate_id.clone(),
            provider,
            label: trimmed.to_owned(),
            account_hint: None,
            config_dir: Some(config_dir),
            is_default: false,
        };
        self.profiles.push(profile.clone());
        self.active_profiles.insert(provider, candidate_id);
        Ok(profile)
    }

    /// Selects an existing profile as active for `provider`.
    ///
    /// # Errors
    ///
    /// Returns [`AgentError::InvalidProfile`] if `profile_id` does not belong to `provider`.
    pub fn set_active_profile(
        &mut self,
        provider: ProviderId,
        profile_id: &str,
    ) -> Result<(), AgentError> {
        if !self
            .profiles
            .iter()
            .any(|p| p.provider == provider && p.id == profile_id)
        {
            return Err(AgentError::InvalidProfile(format!(
                "profile '{profile_id}' not found for {}",
                provider.display_name()
            )));
        }
        self.active_profiles.insert(provider, profile_id.to_owned());
        Ok(())
    }

    /// Removes a non-default profile and resets the active pointer if needed.
    ///
    /// # Errors
    ///
    /// Returns [`AgentError::InvalidProfile`] if the profile does not exist or is the default profile.
    pub fn remove_profile(&mut self, profile_id: &str) -> Result<ProviderId, AgentError> {
        let Some(index) = self.profiles.iter().position(|p| p.id == profile_id) else {
            return Err(AgentError::InvalidProfile(format!(
                "profile '{profile_id}' does not exist"
            )));
        };
        let Some(profile) = self.profiles.get(index) else {
            return Err(AgentError::InvalidProfile(String::from(
                "profile index out of range",
            )));
        };
        if profile.is_default {
            return Err(AgentError::InvalidProfile(String::from(
                "cannot delete the default profile",
            )));
        }
        let provider = profile.provider;
        self.profiles.remove(index);
        self.ensure_defaults();
        Ok(provider)
    }

    /// Updates the cached signed-in account hint (email/plan) for a profile.
    pub fn update_account_hint(
        &mut self,
        provider: ProviderId,
        profile_id: Option<&str>,
        hint: Option<String>,
    ) {
        let target_id = profile_id
            .map(ToOwned::to_owned)
            .or_else(|| self.active_profiles.get(&provider).cloned());
        let Some(target_id) = target_id else {
            return;
        };
        if let Some(profile) = self
            .profiles
            .iter_mut()
            .find(|p| p.provider == provider && p.id == target_id)
        {
            profile.account_hint = hint;
        }
    }

    /// Returns the last user-selected model ID for `provider`, if any (global fallback).
    pub fn preferred_model(&self, provider: ProviderId) -> Option<&str> {
        trimmed_model(self.preferred_models.get(&provider))
    }

    /// Saves a global fallback model ID for `provider`.
    pub fn set_preferred_model(&mut self, provider: ProviderId, model_id: impl Into<String>) {
        let value = model_id.into();
        let trimmed = value.trim();
        if !trimmed.is_empty() {
            self.preferred_models.insert(provider, trimmed.to_owned());
        }
    }

    /// Returns the last user-selected config values for `provider` (global fallback).
    pub fn preferred_config_for(&self, provider: ProviderId) -> BTreeMap<String, String> {
        self.preferred_config
            .get(&provider)
            .cloned()
            .unwrap_or_default()
    }

    /// Saves a non-model config preference for `provider` (global fallback).
    pub fn set_preferred_config(
        &mut self,
        provider: ProviderId,
        option_id: impl Into<String>,
        value: impl Into<String>,
    ) {
        let option_id = option_id.into();
        let value = value.into();
        let option_id = option_id.trim();
        let value = value.trim();
        if option_id.is_empty() || value.is_empty() {
            return;
        }
        self.preferred_config
            .entry(provider)
            .or_default()
            .insert(option_id.to_owned(), value.to_owned());
    }

    /// Stable map key for workspace-scoped prefs (canonical absolute cwd when possible).
    pub fn workspace_prefs_key(cwd: &Path) -> String {
        let canonical = cwd.canonicalize().unwrap_or_else(|_| cwd.to_path_buf());
        canonical.to_string_lossy().into_owned()
    }

    /// Approval mode for `cwd`, falling back to the global default when unset.
    pub fn approval_mode_for_workspace(&self, cwd: &Path) -> ApprovalMode {
        self.workspace_prefs
            .get(&Self::workspace_prefs_key(cwd))
            .and_then(|prefs| prefs.approval_mode)
            .unwrap_or(self.approval_mode)
    }

    /// Saves the approval mode for `cwd` (does not change the global fallback).
    pub fn set_approval_mode_for_workspace(&mut self, cwd: &Path, mode: ApprovalMode) {
        let key = Self::workspace_prefs_key(cwd);
        self.workspace_prefs.entry(key).or_default().approval_mode = Some(mode);
    }

    /// Last model for `provider` in `cwd`, falling back to the global preference.
    pub fn preferred_model_for_workspace(&self, cwd: &Path, provider: ProviderId) -> Option<&str> {
        let key = Self::workspace_prefs_key(cwd);
        if let Some(model) = self
            .workspace_prefs
            .get(&key)
            .and_then(|prefs| trimmed_model(prefs.preferred_models.get(&provider)))
        {
            return Some(model);
        }
        self.preferred_model(provider)
    }

    /// Saves the latest model for `provider` in `cwd` (used by future new chats there).
    pub fn set_preferred_model_for_workspace(
        &mut self,
        cwd: &Path,
        provider: ProviderId,
        model_id: impl Into<String>,
    ) {
        let value = model_id.into();
        let trimmed = value.trim();
        if trimmed.is_empty() {
            return;
        }
        let key = Self::workspace_prefs_key(cwd);
        self.workspace_prefs
            .entry(key)
            .or_default()
            .preferred_models
            .insert(provider, trimmed.to_owned());
    }

    /// Last config values for `provider` in `cwd`, with workspace entries overriding globals.
    pub fn preferred_config_for_workspace(
        &self,
        cwd: &Path,
        provider: ProviderId,
    ) -> BTreeMap<String, String> {
        let mut merged = self.preferred_config_for(provider);
        let key = Self::workspace_prefs_key(cwd);
        if let Some(workspace) = self
            .workspace_prefs
            .get(&key)
            .and_then(|prefs| prefs.preferred_config.get(&provider))
        {
            for (option_id, value) in workspace {
                merged.insert(option_id.clone(), value.clone());
            }
        }
        merged
    }

    /// Saves a non-model config preference for `provider` in `cwd`.
    pub fn set_preferred_config_for_workspace(
        &mut self,
        cwd: &Path,
        provider: ProviderId,
        option_id: impl Into<String>,
        value: impl Into<String>,
    ) {
        let option_id = option_id.into();
        let value = value.into();
        let option_id = option_id.trim();
        let value = value.trim();
        if option_id.is_empty() || value.is_empty() {
            return;
        }
        let key = Self::workspace_prefs_key(cwd);
        self.workspace_prefs
            .entry(key)
            .or_default()
            .preferred_config
            .entry(provider)
            .or_default()
            .insert(option_id.to_owned(), value.to_owned());
    }

    /// Returns the subprocess environment overrides for a profile.
    pub fn env_overrides_for_profile(profile: Option<&AccountProfile>) -> Vec<(String, String)> {
        let Some(profile) = profile else {
            return Vec::new();
        };
        let Some(var) = profile.provider.profile_env_var() else {
            return Vec::new();
        };
        let Some(dir) = &profile.config_dir else {
            return Vec::new();
        };
        vec![(var.to_owned(), dir.display().to_string())]
    }
}

fn trimmed_model(value: Option<&String>) -> Option<&str> {
    value
        .map(String::as_str)
        .map(str::trim)
        .filter(|model| !model.is_empty())
}

fn default_profile_id(provider: ProviderId) -> String {
    format!("{}-default", provider.as_str())
}

/// Writes a minimal Codex home `config.toml` so isolated profiles enable network by default.
fn seed_codex_profile_network_config(
    config_dir: &Path,
    network_access: bool,
) -> Result<(), AgentError> {
    let path = config_dir.join("config.toml");
    if path.exists() {
        return Ok(());
    }
    let contents = format!(
        "# Managed by CresoEdit for this isolated Codex profile.\n\
         [sandbox_workspace_write]\n\
         network_access = {network_access}\n"
    );
    fs::write(path, contents)?;
    Ok(())
}

fn sanitize_slug(label: &str) -> String {
    let mut slug = String::with_capacity(label.len());
    let mut prev_dash = false;
    for ch in label.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash && !slug.is_empty() {
            slug.push('-');
            prev_dash = true;
        }
    }
    let trimmed = slug.trim_matches('-');
    if trimmed.is_empty() {
        String::from("profile")
    } else {
        trimmed.to_owned()
    }
}

fn preserve_unreadable(path: &Path, raw: &[u8], prefix: &str) -> Result<(), AgentError> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let mut backup = tempfile::Builder::new()
        .prefix(prefix)
        .suffix(".json")
        .tempfile_in(parent)?;
    backup.write_all(raw)?;
    backup.as_file().sync_all()?;
    let (_, backup_path) = backup.keep().map_err(|err| err.error)?;
    warn!(path = %backup_path.display(), "Preserved unreadable agents.json");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provider_visibility_defaults_on_and_persists_independently() -> Result<(), AgentError> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("agents.json");
        std::fs::write(&path, r#"{"default_provider":"claude"}"#)?;
        let mut config = AgentProfilesConfig::load_from(&path);
        assert_eq!(
            config.enabled_providers().collect::<Vec<_>>(),
            ALL_PROVIDERS
        );
        assert!(config.set_provider_enabled(ProviderId::Claude, false));
        assert!(!config.set_provider_enabled(ProviderId::Claude, false));
        config.save_to(&path)?;

        let mut config = AgentProfilesConfig::load_from(&path);
        assert_eq!(config.default_provider, ProviderId::Claude);
        assert!(!config.is_provider_enabled(ProviderId::Claude));
        assert!(config.is_provider_enabled(ProviderId::Codex));
        assert!(config.set_provider_enabled(ProviderId::Claude, true));
        assert_eq!(
            config.enabled_providers().collect::<Vec<_>>(),
            ALL_PROVIDERS
        );
        Ok(())
    }

    #[test]
    fn defaults_populate_all_providers() {
        let config = AgentProfilesConfig::default();
        for provider in ALL_PROVIDERS {
            let active = config.active_profile(provider);
            assert!(active.is_some());
            assert_eq!(active.map(|p| p.is_default), Some(true));
        }
    }

    #[test]
    fn isolated_profiles_create_env_overrides_for_codex_and_cursor() -> Result<(), AgentError> {
        let temp = tempfile::tempdir()?;
        let mut config = AgentProfilesConfig::default();

        let codex_work =
            config.add_isolated_profile(ProviderId::Codex, "Work Account", temp.path())?;
        let config_dir = codex_work
            .config_dir
            .as_ref()
            .ok_or_else(|| AgentError::InvalidProfile(String::from("missing codex config dir")))?;
        assert!(config_dir.exists());
        let seeded_toml = std::fs::read_to_string(config_dir.join("config.toml"))?;
        assert!(seeded_toml.contains("network_access = true"));
        let env = AgentProfilesConfig::env_overrides_for_profile(Some(&codex_work));
        assert_eq!(env.len(), 1);
        assert_eq!(env.first().map(|(k, _)| k.as_str()), Some("CODEX_HOME"));

        let cursor_priv =
            config.add_isolated_profile(ProviderId::Cursor, "Personal", temp.path())?;
        let env_cur = AgentProfilesConfig::env_overrides_for_profile(Some(&cursor_priv));
        assert_eq!(
            env_cur.first().map(|(k, _)| k.as_str()),
            Some("CURSOR_CONFIG_DIR")
        );

        let agy_err = config.add_isolated_profile(ProviderId::Antigravity, "Second", temp.path());
        assert!(matches!(agy_err, Err(AgentError::Unsupported(_))));

        // Persist and reload cleanly.
        let save_path = temp.path().join("agents.json");
        config.save_to(&save_path)?;
        let reloaded = AgentProfilesConfig::load_from(&save_path);
        assert_eq!(reloaded.profiles_for(ProviderId::Codex).len(), 2);
        assert_eq!(
            reloaded
                .active_profile(ProviderId::Codex)
                .map(|p| p.id.as_str()),
            Some(codex_work.id.as_str())
        );

        Ok(())
    }

    #[test]
    fn codex_network_access_defaults_on_and_persists() -> Result<(), AgentError> {
        let temp = tempfile::tempdir()?;
        let path = temp.path().join("agents.json");
        let mut config = AgentProfilesConfig::default();
        assert!(config.codex_network_access);
        config.codex_network_access = false;
        config.save_to(&path)?;
        let reloaded = AgentProfilesConfig::load_from(&path);
        assert_eq!(reloaded.schema_version, SCHEMA_VERSION);
        assert!(!reloaded.codex_network_access);
        Ok(())
    }

    #[test]
    fn unsupported_schema_is_backed_up_and_replaced_with_defaults() -> Result<(), AgentError> {
        let temp = tempfile::tempdir()?;
        let path = temp.path().join("agents.json");
        std::fs::write(&path, r#"{"schema_version":9,"default_provider":"codex"}"#)?;
        let recovered = AgentProfilesConfig::load_from(&path);
        assert_eq!(recovered.schema_version, SCHEMA_VERSION);
        let backups = std::fs::read_dir(temp.path())?
            .filter_map(Result::ok)
            .filter(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with("agents-recovery")
            })
            .count();
        assert_eq!(backups, 1);
        Ok(())
    }

    #[test]
    fn preferred_models_persist_independently_per_provider() -> Result<(), AgentError> {
        let temp = tempfile::tempdir()?;
        let save_path = temp.path().join("agents.json");

        let mut config = AgentProfilesConfig::default();
        assert_eq!(config.preferred_model(ProviderId::Antigravity), None);
        config.set_preferred_model(ProviderId::Antigravity, "gemini-3-pro");
        config.set_preferred_model(ProviderId::Codex, "gpt-5.4");
        config.set_preferred_model(ProviderId::Cursor, "claude-4.5-sonnet");
        // Latest change for a provider overwrites only that provider's saved model.
        config.set_preferred_model(ProviderId::Codex, "gpt-5-codex");
        config.set_preferred_model(ProviderId::Cursor, "   ");

        config.save_to(&save_path)?;
        let reloaded = AgentProfilesConfig::load_from(&save_path);
        assert_eq!(
            reloaded.preferred_model(ProviderId::Antigravity),
            Some("gemini-3-pro")
        );
        assert_eq!(
            reloaded.preferred_model(ProviderId::Codex),
            Some("gpt-5-codex")
        );
        assert_eq!(
            reloaded.preferred_model(ProviderId::Cursor),
            Some("claude-4.5-sonnet")
        );
        Ok(())
    }

    #[test]
    fn preferred_config_persists_independently_per_provider() -> Result<(), AgentError> {
        let temp = tempfile::tempdir()?;
        let save_path = temp.path().join("agents.json");

        let mut config = AgentProfilesConfig::default();
        assert!(config.preferred_config_for(ProviderId::Codex).is_empty());
        config.set_preferred_config(ProviderId::Codex, "reasoning_effort", "high");
        config.set_preferred_config(ProviderId::Cursor, "thought_level", "extra_high");
        config.set_preferred_config(ProviderId::Codex, "reasoning_effort", "medium");
        config.set_preferred_config(ProviderId::Codex, "   ", "ignored");
        config.set_preferred_config(ProviderId::Codex, "reasoning_effort", "  ");

        config.save_to(&save_path)?;
        let reloaded = AgentProfilesConfig::load_from(&save_path);
        assert_eq!(
            reloaded
                .preferred_config_for(ProviderId::Codex)
                .get("reasoning_effort")
                .map(String::as_str),
            Some("medium")
        );
        assert_eq!(
            reloaded
                .preferred_config_for(ProviderId::Cursor)
                .get("thought_level")
                .map(String::as_str),
            Some("extra_high")
        );
        assert!(
            reloaded
                .preferred_config_for(ProviderId::Antigravity)
                .is_empty()
        );
        Ok(())
    }

    #[test]
    fn workspace_prefs_isolate_models_and_approval_per_cwd() -> Result<(), AgentError> {
        let temp = tempfile::tempdir()?;
        let private = temp.path().join("private");
        let work = temp.path().join("work");
        std::fs::create_dir_all(&private)?;
        std::fs::create_dir_all(&work)?;
        let save_path = temp.path().join("agents.json");

        let mut config = AgentProfilesConfig::default();
        config.set_preferred_model(ProviderId::Codex, "gpt-global");
        config.set_preferred_config(ProviderId::Codex, "reasoning_effort", "low");

        // Unconfigured workspace inherits globals.
        assert_eq!(
            config.approval_mode_for_workspace(&private),
            ApprovalMode::Ask
        );
        assert_eq!(
            config.preferred_model_for_workspace(&private, ProviderId::Codex),
            Some("gpt-global")
        );
        assert_eq!(
            config
                .preferred_config_for_workspace(&private, ProviderId::Codex)
                .get("reasoning_effort")
                .map(String::as_str),
            Some("low")
        );

        config.set_approval_mode_for_workspace(&private, ApprovalMode::AutoApprove);
        config.set_preferred_model_for_workspace(&private, ProviderId::Codex, "gpt-private");
        config.set_preferred_config_for_workspace(
            &private,
            ProviderId::Codex,
            "reasoning_effort",
            "high",
        );
        config.set_preferred_model_for_workspace(&work, ProviderId::Codex, "gpt-work");
        config.set_preferred_model_for_workspace(&work, ProviderId::Codex, "   ");
        config.set_approval_mode_for_workspace(&work, ApprovalMode::Ask);

        assert_eq!(
            config.approval_mode_for_workspace(&private),
            ApprovalMode::AutoApprove
        );
        assert_eq!(
            config.preferred_model_for_workspace(&private, ProviderId::Codex),
            Some("gpt-private")
        );
        assert_eq!(
            config
                .preferred_config_for_workspace(&private, ProviderId::Codex)
                .get("reasoning_effort")
                .map(String::as_str),
            Some("high")
        );
        // Work keeps its own model; blank writes are ignored; approval is Ask.
        assert_eq!(
            config.preferred_model_for_workspace(&work, ProviderId::Codex),
            Some("gpt-work")
        );
        assert_eq!(config.approval_mode_for_workspace(&work), ApprovalMode::Ask);
        // Globals unchanged by workspace writes.
        assert_eq!(config.approval_mode, ApprovalMode::Ask);
        assert_eq!(
            config.preferred_model(ProviderId::Codex),
            Some("gpt-global")
        );

        config.save_to(&save_path)?;
        let reloaded = AgentProfilesConfig::load_from(&save_path);
        assert_eq!(
            reloaded.approval_mode_for_workspace(&private),
            ApprovalMode::AutoApprove
        );
        assert_eq!(
            reloaded.preferred_model_for_workspace(&private, ProviderId::Codex),
            Some("gpt-private")
        );
        assert_eq!(
            reloaded.preferred_model_for_workspace(&work, ProviderId::Codex),
            Some("gpt-work")
        );
        assert_eq!(
            reloaded
                .preferred_config_for_workspace(&private, ProviderId::Codex)
                .get("reasoning_effort")
                .map(String::as_str),
            Some("high")
        );
        // Workspace without an entry still falls back to globals after reload.
        let other = temp.path().join("other");
        std::fs::create_dir_all(&other)?;
        assert_eq!(
            reloaded.preferred_model_for_workspace(&other, ProviderId::Codex),
            Some("gpt-global")
        );
        Ok(())
    }
}
