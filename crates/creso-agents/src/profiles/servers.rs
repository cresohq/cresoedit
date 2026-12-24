//! Account profiles that run on the user's own model servers: the list of custom servers with
//! their profiles, and how chats enter and leave the profile of any server (Ollama included).

use std::collections::BTreeMap;
use std::path::Path;

use super::{AgentProfilesConfig, sanitize_slug};
use crate::custom_server::{
    self, CUSTOM_SERVER_PROVIDERS, CustomServerBackend, custom_server_profile_id,
    is_custom_server_profile_id, normalize_base_url,
};
use crate::ollama::launch::model_from_option_value;
use crate::ollama::{ollama_profile_id, supports_ollama};
use crate::{
    AccountProfile, AgentError, ChatMessageRole, CustomServer, OLLAMA_PROFILE_LABEL, ProviderId,
    ServerCheck, StoredChat,
};

/// Longest server name; it shows in account menus.
const MAX_SERVER_NAME_CHARS: usize = 40;

/// Model and thinking config a chat starts its next session with.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ChatStartOptions {
    /// Model ID (`None`: the profile's own choice).
    pub model: Option<String>,
    /// Non-model config values (reasoning effort, thinking level).
    pub config: BTreeMap<String, String>,
}

impl AgentProfilesConfig {
    /// Makes the profiles of custom servers match the server list: one per server and provider
    /// that can use it, after the provider's other profiles.
    pub(super) fn sync_custom_server_profiles(&mut self) {
        self.profiles
            .retain(|profile| profile.custom_server.is_none());
        for server in &self.custom_servers {
            for provider in CUSTOM_SERVER_PROVIDERS {
                if !server.supports(provider) {
                    continue;
                }
                self.profiles.push(AccountProfile {
                    id: custom_server_profile_id(provider, &server.id),
                    provider,
                    label: server.name.clone(),
                    account_hint: None,
                    config_dir: None,
                    is_default: false,
                    use_api_key: false,
                    ollama: None,
                    custom_server: Some(server.backend()),
                });
            }
        }
    }

    /// The custom server `id`.
    pub fn custom_server(&self, id: &str) -> Option<&CustomServer> {
        self.custom_servers.iter().find(|server| server.id == id)
    }

    /// Adds a custom server, or changes the name and address of the existing server `id`.
    /// Returns the server's ID.
    ///
    /// # Errors
    ///
    /// Returns [`AgentError::CustomServer`] with a message for the user when the name is empty,
    /// too long, or taken, the address is not usable, or the server `id` is gone.
    pub fn save_custom_server(
        &mut self,
        id: Option<&str>,
        name: &str,
        address: &str,
    ) -> Result<String, AgentError> {
        let name = self.valid_server_name(id, name)?;
        let base_url = normalize_base_url(address)?;
        let id = if let Some(id) = id {
            let server = self
                .custom_servers
                .iter_mut()
                .find(|server| server.id == id)
                .ok_or_else(|| {
                    AgentError::CustomServer(String::from("This server was removed."))
                })?;
            if server.base_url != base_url {
                server.base_url = base_url;
                server.responses_api = None;
                server.messages_api = None;
            }
            server.name = name;
            server.id.clone()
        } else {
            let id = self.free_server_id(&name);
            self.custom_servers.push(CustomServer {
                id: id.clone(),
                name,
                base_url,
                has_api_key: false,
                responses_api: None,
                messages_api: None,
                last_model: None,
            });
            id
        };
        self.ensure_defaults();
        Ok(id)
    }

    fn valid_server_name(&self, id: Option<&str>, name: &str) -> Result<String, AgentError> {
        let fail = |message: String| Err(AgentError::CustomServer(message));
        let name = name.trim();
        if name.is_empty() {
            return fail(String::from("Enter a name for the server."));
        }
        if name.chars().count() > MAX_SERVER_NAME_CHARS || name.chars().any(char::is_control) {
            return fail(format!(
                "Use a name of at most {MAX_SERVER_NAME_CHARS} characters."
            ));
        }
        let lower = name.to_lowercase();
        let taken = self
            .custom_servers
            .iter()
            .any(|server| Some(server.id.as_str()) != id && server.name.to_lowercase() == lower);
        // Two accounts with the same name could not be told apart.
        if taken || lower == OLLAMA_PROFILE_LABEL.to_lowercase() {
            return fail(format!("“{name}” is already in use. Pick another name."));
        }
        Ok(name.to_owned())
    }

    /// An ID for a new server called `name` that no other server has.
    fn free_server_id(&self, name: &str) -> String {
        let slug = sanitize_slug(name);
        let mut id = slug.clone();
        let mut suffix = 2_u32;
        while self.custom_server(&id).is_some() {
            id = format!("{slug}-{suffix}");
            suffix = suffix.saturating_add(1);
        }
        id
    }

    /// Removes the custom server `id` and its profiles. The caller deletes its stored key.
    /// Returns whether it existed.
    pub fn remove_custom_server(&mut self, id: &str) -> bool {
        let before = self.custom_servers.len();
        self.custom_servers.retain(|server| server.id != id);
        let removed = self.custom_servers.len() != before;
        if removed {
            self.ensure_defaults();
        }
        removed
    }

    /// Records whether a key for the custom server `id` is stored. Returns whether that changed.
    pub fn set_custom_server_has_key(&mut self, id: &str, has_api_key: bool) -> bool {
        self.update_custom_server(id, |server| {
            std::mem::replace(&mut server.has_api_key, has_api_key) != has_api_key
        })
    }

    /// Records which APIs the custom server `id` offers, as `check` of `base_url` found. What
    /// the check could not tell stays as it was. Returns whether anything changed.
    pub fn set_custom_server_apis(
        &mut self,
        id: &str,
        base_url: &str,
        check: &ServerCheck,
    ) -> bool {
        self.update_custom_server(id, |server| {
            if server.base_url != base_url {
                return false;
            }
            let found = (
                check.responses_api.or(server.responses_api),
                check.messages_api.or(server.messages_api),
            );
            let before = (server.responses_api, server.messages_api);
            (server.responses_api, server.messages_api) = found;
            found != before
        })
    }

    /// Runs `change` on the custom server `id` and updates the profiles when it returns `true`.
    fn update_custom_server(
        &mut self,
        id: &str,
        change: impl FnOnce(&mut CustomServer) -> bool,
    ) -> bool {
        let changed = self
            .custom_servers
            .iter_mut()
            .find(|server| server.id == id)
            .is_some_and(change);
        if changed {
            self.ensure_defaults();
        }
        changed
    }

    /// Remembers the model picked in a chat on the model server profile `profile_id` (`value` as
    /// the chat's model option sends it) as the model new chats on that server start on.
    pub fn remember_server_model(&mut self, profile_id: Option<&str>, value: &str) {
        let Some(profile) = profile_id.and_then(|id| self.profile_by_id(id)) else {
            return;
        };
        let (provider, value) = (profile.provider, value.trim());
        if let Some(server_id) = profile.custom_server.as_ref().map(|s| s.id.clone()) {
            let model = custom_server::model_from_option_value(provider, value);
            self.update_custom_server(&server_id, |server| {
                let changed = !model.is_empty() && server.last_model.as_ref() != Some(&model);
                if changed {
                    server.last_model = Some(model);
                }
                changed
            });
        } else if profile.ollama.is_some() {
            let model = model_from_option_value(provider, value);
            if !model.is_empty() && self.ollama.last_model.as_ref() != Some(&model) {
                self.ollama.last_model = Some(model);
                self.ensure_defaults();
            }
        }
    }

    /// Whether chats of `provider` offer a choice of account profiles: providers with isolated
    /// accounts, and those with a profile for a model server.
    pub fn has_profile_choice(&self, provider: ProviderId) -> bool {
        provider.supports_isolated_profiles()
            || (self.ollama.enabled && supports_ollama(provider))
            || self
                .custom_servers
                .iter()
                .any(|server| server.supports(provider))
    }

    /// Whether the profile `profile_id` runs on a model server (Ollama or a custom one).
    pub fn is_server_profile(&self, profile_id: Option<&str>) -> bool {
        profile_id
            .and_then(|id| self.profile_by_id(id))
            .is_some_and(AccountProfile::is_model_server)
    }

    /// Whether a chat of `provider` on the profile `profile_id` has to start its agent again
    /// after a model change.
    ///
    /// Claude Code learns the model of its background tasks and subagents only at its start.
    /// On a custom server, it and Codex also learn the model's context size only then.
    pub fn model_change_needs_restart(
        &self,
        provider: ProviderId,
        profile_id: Option<&str>,
    ) -> bool {
        match provider {
            ProviderId::Claude => self.is_server_profile(profile_id),
            ProviderId::Codex => self.profile_custom_server(profile_id).is_some(),
            _ => false,
        }
    }

    /// The custom server the profile `profile_id` runs on, if it is one's.
    pub fn profile_custom_server(&self, profile_id: Option<&str>) -> Option<&CustomServerBackend> {
        self.profile_by_id(profile_id?)?.custom_server.as_ref()
    }

    /// The custom server behind `provider`'s profile `profile_id` when that profile is not
    /// offered because the server lacks the API the agent needs. A chat on it stays there, so
    /// that its conversation never moves from the user's own server to a cloud account unasked.
    pub fn unsupported_custom_server(
        &self,
        provider: ProviderId,
        profile_id: Option<&str>,
    ) -> Option<&CustomServer> {
        let profile_id = profile_id?;
        self.custom_servers.iter().find(|server| {
            !server.supports(provider)
                && custom_server_profile_id(provider, &server.id) == profile_id
        })
    }

    /// Whether `profile_id` names `provider`'s profile for a model server that is gone (the
    /// server was removed, or Ollama is off).
    pub fn has_vanished_server_profile(
        &self,
        provider: ProviderId,
        profile_id: Option<&str>,
    ) -> bool {
        is_server_profile_id(provider, profile_id)
            && profile_id.is_some_and(|id| self.profile_by_id(id).is_none())
            && self
                .unsupported_custom_server(provider, profile_id)
                .is_none()
    }

    /// What a chat of `provider` in `cwd` starts with after switching from the profile
    /// `from_profile` to `to`, given the chat's current `model` and `config`.
    ///
    /// The models and options of a model server differ from those of the provider's accounts and
    /// of other servers, so the chat's values do not carry over to or from one: the chat starts
    /// on the workspace's preferred config, and on the preferred model when it does not enter a
    /// server (there it picks one of the server's models). Between two accounts it keeps its
    /// values.
    pub fn account_switch_start(
        &self,
        cwd: &Path,
        provider: ProviderId,
        from_profile: Option<&str>,
        to: &AccountProfile,
        current: ChatStartOptions,
    ) -> ChatStartOptions {
        let leaves_server = is_server_profile_id(provider, from_profile);
        let same_backend = if to.is_model_server() {
            from_profile == Some(to.id.as_str())
        } else {
            !leaves_server
        };
        if same_backend {
            return current;
        }
        let model = if to.is_model_server() {
            None
        } else {
            self.preferred_model_for_workspace(cwd, provider)
                .map(ToOwned::to_owned)
        };
        ChatStartOptions {
            model,
            config: self.preferred_config_for_workspace(cwd, provider),
        }
    }

    /// Moves a stored chat whose model server is gone (removed, or Ollama turned off) to the
    /// provider's active profile and the workspace's preferred model. Its session there cannot
    /// be resumed there, so the next message starts a fresh one with the conversation so far.
    /// Returns whether the chat changed.
    pub fn leave_vanished_server_profile(&self, chat: &mut StoredChat) -> bool {
        if !self.has_vanished_server_profile(chat.provider, chat.profile_id.as_deref()) {
            return false;
        }
        let profile = self.active_profile(chat.provider);
        chat.profile_id = profile.map(|p| p.id.clone());
        chat.profile_label = profile.map_or_else(|| String::from("Default"), |p| p.label.clone());
        chat.account_label = profile.and_then(|p| p.account_hint.clone());
        chat.model_id = self
            .preferred_model_for_workspace(&chat.cwd, chat.provider)
            .map(ToOwned::to_owned);
        if let Some(previous) = chat.remote_session_id.take() {
            chat.previous_remote_session_id = Some(previous);
        }
        chat.needs_history_handoff = chat.messages.iter().any(|message| {
            matches!(
                message.role,
                ChatMessageRole::User | ChatMessageRole::Assistant
            ) && !message.text.trim().is_empty()
        });
        true
    }
}

/// Whether `profile_id` is the ID of `provider`'s profile for a model server, whether or not
/// that profile exists right now.
pub(crate) fn is_server_profile_id(provider: ProviderId, profile_id: Option<&str>) -> bool {
    profile_id.is_some_and(|id| {
        id == ollama_profile_id(provider) || is_custom_server_profile_id(provider, id)
    })
}

#[cfg(test)]
mod switch_tests;
#[cfg(test)]
mod tests;
