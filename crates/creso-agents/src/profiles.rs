//! Persistent multi-account profile store and binary overrides (`agents.json`).
//!
//! Format version [`SCHEMA_VERSION`] is required. Unreadable, corrupt, or unsupported files are
//! backed up and replaced with defaults (see `storage`). Entries of providers this build does not
//! know are kept (see `foreign`).

mod file_sync;
mod folder_move;
mod foreign;
mod launch_env;
mod merge;
mod ollama;
mod servers;
mod storage;

pub use file_sync::{ProfilesChange, ProfilesDiskCheck, ProfilesFileSync, ProfilesWrite};
pub use servers::ChatStartOptions;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use tracing::warn;

use crate::{
    ALL_PROVIDERS, AccountProfile, AgentError, ApprovalMode, CustomServer, OllamaSettings,
    ProviderId,
};

/// Filename stored inside CresoEdit's platform config directory.
const AGENTS_CONFIG_FILE: &str = "agents.json";

/// Current `agents.json` schema. Bump only for breaking field changes after 1.0.
pub const SCHEMA_VERSION: u32 = 1;

/// Default provider for new installs and in place of a default this build does not know.
const FALLBACK_DEFAULT_PROVIDER: ProviderId = ProviderId::Antigravity;

/// Account profile a stored chat connects with (see [`AgentProfilesConfig::resolve_chat_profile`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChatProfile<'a> {
    /// Connect with this profile (`None`: the CLI's own default location).
    Use(Option<&'a AccountProfile>),
    /// The chat's isolated profile no longer exists. Connecting with another account would start
    /// a different conversation, so the user has to pick one.
    Missing,
}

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
    /// Local Ollama models for Codex, `OpenCode`, and Claude Code chats (off by default).
    #[serde(default, skip_serializing_if = "OllamaSettings::is_default")]
    pub ollama: OllamaSettings,
    /// The user's own OpenAI-compatible servers (none by default).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub custom_servers: Vec<CustomServer>,
    /// Entries of providers unknown to this build, written back unchanged on save.
    #[serde(skip)]
    foreign: serde_json::Value,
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
            default_provider: FALLBACK_DEFAULT_PROVIDER,
            approval_mode: ApprovalMode::Ask,
            codex_network_access: default_codex_network_access(),
            preferred_models: BTreeMap::new(),
            preferred_config: BTreeMap::new(),
            workspace_prefs: BTreeMap::new(),
            ollama: OllamaSettings::default(),
            custom_servers: Vec::new(),
            foreign: serde_json::Value::Null,
        };
        config.ensure_defaults();
        config
    }
}

impl AgentProfilesConfig {
    /// These settings with the entries of `other` that this version does not know. They get lost
    /// on the way to another program.
    #[must_use]
    pub fn with_unknown_of(&self, other: &Self) -> Self {
        Self {
            foreign: other.foreign.clone(),
            ..self.clone()
        }
    }

    /// Returns the default platform config path (`~/Library/Application Support/cresoedit/agents.json` on macOS).
    pub fn default_path() -> PathBuf {
        creso_core::paths::config_base()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("cresoedit")
            .join(AGENTS_CONFIG_FILE)
    }

    /// Returns the base directory where isolated per-profile CLI config folders are created.
    pub fn default_profiles_root() -> PathBuf {
        creso_core::paths::config_base()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("cresoedit")
            .join("agent-profiles")
    }

    /// Loads configuration from `path`, falling back to defaults if it is missing or unusable.
    ///
    /// A file that exists but cannot be read or parsed is kept as an `agents-recovery*.json`
    /// backup next to it first, so the next save does not overwrite the user's settings.
    pub fn load_from(path: &Path) -> Self {
        Self::load_with_backup(path).0
    }

    /// [`Self::load_from`], and whether the file is unusable but backed up, so a save may
    /// replace it.
    fn load_with_backup(path: &Path) -> (Self, bool) {
        let (raw, mut backed_up) = storage::read(path);
        let mut config = raw.map_or_else(Self::default, |raw| {
            Self::parse(&raw).unwrap_or_else(|err| {
                backed_up = storage::back_up(path, raw.as_bytes());
                warn!(
                    path = %path.display(),
                    error = %err,
                    "Failed to parse agents.json; using defaults"
                );
                Self::default()
            })
        });
        config.ensure_defaults();
        (config, backed_up)
    }

    fn parse(raw: &str) -> Result<Self, AgentError> {
        Self::from_json(serde_json::from_str(raw)?)
    }

    fn from_json(mut value: serde_json::Value) -> Result<Self, AgentError> {
        let foreign = foreign::split(&mut value);
        let mut config: Self = serde_json::from_value(value)?;
        config.foreign = foreign;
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

    /// Loads configuration from `path` strictly read-only, falling back to defaults if missing,
    /// unreadable, or invalid without creating backups or writing to disk.
    pub fn load_read_only_from(path: &Path) -> Self {
        let mut config = storage::read_only(path).map_or_else(Self::default, |raw| {
            Self::parse(&raw).unwrap_or_else(|err| {
                warn!(
                    path = %path.display(),
                    error = %err,
                    "Failed to parse agents.json; using defaults"
                );
                Self::default()
            })
        });
        config.ensure_defaults();
        config
    }

    /// Loads configuration from the platform default path strictly read-only.
    pub fn load_read_only_default() -> Self {
        Self::load_read_only_from(&Self::default_path())
    }

    /// Persists the configuration atomically to `path`.
    ///
    /// # Errors
    ///
    /// Returns [`AgentError::Io`] or [`AgentError::Json`] if writing fails.
    pub fn save_to(&self, path: &Path) -> Result<(), AgentError> {
        let serialized = serde_json::to_string_pretty(&self.to_json()?)?;
        storage::write_atomically(path, serialized.as_bytes())
    }

    /// The settings as saved, with the entries of providers this build does not know.
    fn to_json(&self) -> Result<serde_json::Value, AgentError> {
        let mut normalized = self.clone();
        normalized.schema_version = SCHEMA_VERSION;
        // Model server profiles follow their settings; they are added again on load.
        normalized
            .profiles
            .retain(|profile| !profile.is_model_server());
        let mut value = serde_json::to_value(&normalized)?;
        if !self.foreign.is_null() {
            let default_replaced = self.default_provider == FALLBACK_DEFAULT_PROVIDER;
            foreign::merge(&mut value, &self.foreign, default_replaced);
        }
        Ok(value)
    }

    /// Ensures every built-in provider has at least one default profile and a valid active pointer.
    pub fn ensure_defaults(&mut self) {
        self.sync_ollama_profiles();
        self.sync_custom_server_profiles();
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
                    use_api_key: false,
                    ollama: None,
                    custom_server: None,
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

    /// Picks the provider new chats start with, also in place of one this build does not know.
    pub fn set_default_provider(&mut self, provider: ProviderId) {
        self.default_provider = provider;
        foreign::forget_default(&mut self.foreign);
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

    /// Resolves the profile a stored chat of `provider` connects with.
    ///
    /// A chat without a stored profile uses the active one. A stored profile that is gone is
    /// [`ChatProfile::Missing`] for providers with isolated accounts; providers without them only
    /// have one account, so they keep using the active profile. So does a chat on a
    /// model server's profile after the server was removed (or Ollama turned off): it shares the CLI's
    /// account location, so the active profile does not start a different conversation store.
    /// A chat on a server that still exists but lacks the agent's API is missing its profile.
    pub fn resolve_chat_profile(
        &self,
        provider: ProviderId,
        profile_id: Option<&str>,
    ) -> ChatProfile<'_> {
        let Some(profile_id) = profile_id else {
            return ChatProfile::Use(self.active_profile(provider));
        };
        match self
            .profiles
            .iter()
            .find(|p| p.provider == provider && p.id == profile_id)
        {
            Some(profile) => ChatProfile::Use(Some(profile)),
            None if self
                .unsupported_custom_server(provider, Some(profile_id))
                .is_some() =>
            {
                ChatProfile::Missing
            }
            None if provider.supports_isolated_profiles()
                && !servers::is_server_profile_id(provider, Some(profile_id)) =>
            {
                ChatProfile::Missing
            }
            None => ChatProfile::Use(self.active_profile(provider)),
        }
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
            use_api_key: false,
            ollama: None,
            custom_server: None,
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
        if profile.is_default || profile.is_model_server() {
            return Err(AgentError::InvalidProfile(String::from(
                "cannot delete a built-in profile",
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

    /// Forgets the global fallback model for `provider`, so its CLI picks one again.
    pub fn clear_preferred_model(&mut self, provider: ProviderId) {
        self.preferred_models.remove(&provider);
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

#[cfg(test)]
mod tests;
