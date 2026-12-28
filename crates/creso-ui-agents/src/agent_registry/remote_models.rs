//! Models and thinking levels for the Remote Companion's New Chat and options sheets, and model
//! or thinking choices for chats that are not connected yet.

use std::collections::BTreeMap;
use std::path::Path;

use creso_agents::claude_mode::{MODE_OPTION_ID, PERMISSION_OPTION_ID};
use creso_agents::{ConfigOption, LocalSessionId, ProviderId};
use creso_kit::{App, BorrowAppContext};
use creso_pilot::{PilotThinking, ThinkingChoice};
use creso_remote::{ModelOptionDto, ProviderModelsDto, ProviderModelsReply, ThinkingOptionDto};
use tracing::warn;

use super::AgentRegistry;
use super::chat_start::ChatStart;
use super::runtime::normalize_workspace_path;
use crate::agent_panel::DormantChoice;
use crate::model_catalog::ModelCatalog;
use creso_ui_shared::agent_profiles::SharedAgentProfiles;

impl AgentRegistry {
    /// A model or option change from the Companion: recorded without starting the CLI when the
    /// chat is not connected and the option is the model or thinking level, otherwise applied
    /// on the (re)connected chat.
    pub(super) fn handle_remote_set_option(
        cwd: &Path,
        chat_id: &str,
        option_id: String,
        value: String,
        cx: &mut App,
    ) {
        if option_id == PERMISSION_OPTION_ID {
            Self::handle_remote_permission(cwd, chat_id, &value, cx);
            return;
        }
        let Some(local_id) = Self::find_local_id_by_chat_id(cwd, chat_id, cx) else {
            return;
        };
        if option_id == MODE_OPTION_ID && Self::is_claude_chat(cwd, local_id, cx) {
            // Its permissions change only through the permission control, gated by the server.
            warn!(
                chat_id,
                "Ignored a raw mode change for a Claude chat from the Companion"
            );
            return;
        }
        if Self::is_foreign_server_model(cwd, local_id, &option_id, &value, cx) {
            // The Companion offered the agent's cloud models: connect the chat to show its own.
            Self::ensure_session_connected(cwd, local_id, cx);
            return;
        }
        if !Self::choose_option_while_dormant(cwd, local_id, &option_id, &value, cx) {
            let live_id = Self::ensure_session_connected(cwd, local_id, cx);
            let _ = Self::set_config_option(cwd, live_id, option_id, value, cx);
        }
    }

    /// Whether `value` picks a model for a chat on a custom server that the chat does not offer.
    /// Before the first connection it offers none, as only the server knows its models.
    fn is_foreign_server_model(
        cwd: &Path,
        local_id: LocalSessionId,
        option_id: &str,
        value: &str,
        cx: &App,
    ) -> bool {
        cx.global::<Self>()
            .workspaces
            .get(&normalize_workspace_path(cwd))
            .and_then(|rt| rt.session(local_id))
            .filter(|s| Self::custom_server_profile(s.profile_id.as_deref(), cx).is_some())
            .is_some_and(|s| s.is_unoffered_model(option_id, value))
    }

    fn is_claude_chat(cwd: &Path, local_id: LocalSessionId, cx: &App) -> bool {
        cx.global::<Self>()
            .workspaces
            .get(&normalize_workspace_path(cwd))
            .and_then(|rt| rt.session(local_id))
            .is_some_and(|s| s.provider == ProviderId::Claude)
    }

    /// Starts a chat the Companion asked for and selects it in open windows.
    pub(super) fn create_remote_chat(
        cwd: &Path,
        provider: ProviderId,
        profile_id: Option<&str>,
        start: ChatStart,
        initial_prompt: Option<&str>,
        cx: &mut App,
    ) {
        match Self::create_chat(cwd, provider, profile_id, start, initial_prompt, None, cx) {
            Ok(created) => Self::select_chat_in_attached_windows(cwd, &created.chat_id, cx),
            Err(err) => warn!(%err, cwd = %cwd.display(), "Remote create_chat failed"),
        }
    }

    /// Answers with `provider`'s models and thinking levels once its CLI listed them (only the
    /// first request per app session starts the CLI).
    pub(super) fn reply_provider_models(
        cwd: &Path,
        provider: ProviderId,
        reply: ProviderModelsReply,
        cx: &mut App,
    ) {
        let cwd = normalize_workspace_path(cwd);
        ModelCatalog::when_settled(provider, cx, move |cx| {
            reply.respond(provider_models(&cwd, provider, cx));
        });
    }

    /// Records a model or thinking choice on a chat that is not connected, without starting its
    /// CLI; it applies when the chat connects. Remembered as the workspace's preferred value like
    /// a choice on a connected chat. `false` when the chat is connected or the option is neither.
    pub fn choose_option_while_dormant(
        cwd: &Path,
        local_id: LocalSessionId,
        option_id: &str,
        value: &str,
        cx: &mut App,
    ) -> bool {
        let canonical_cwd = normalize_workspace_path(cwd);
        let Some((provider, model)) = cx
            .try_global::<Self>()
            .and_then(|reg| reg.workspaces.get(&canonical_cwd)?.session(local_id))
            .filter(|s| !s.hub_connected)
            .map(|s| ((s.provider, s.profile_id.clone()), s.selected_model.clone()))
        else {
            return false;
        };
        let (provider, profile_id) = provider;
        let known = ModelCatalog::thought_options(provider, model.as_deref(), cx);
        let new_model_known = ModelCatalog::thought_options(provider, Some(value.trim()), cx);
        let chosen = cx.update_global::<Self, _>(|reg, cx| {
            let session = reg
                .workspaces
                .get_mut(&canonical_cwd)?
                .session_mut(local_id)?;
            let session_cwd = session.cwd.clone();
            let choice = session.choose_while_dormant(option_id, value, &known)?;
            if choice == DormantChoice::Model {
                session.drop_unoffered_thinking(&new_model_known);
                reg.persist_live_session_inner(&canonical_cwd, local_id, cx);
            }
            Some((choice, session_cwd))
        });
        let Some((choice, session_cwd)) = chosen else {
            return false;
        };
        let is_model = choice == DormantChoice::Model;
        Self::remember_provider_preference(
            &session_cwd,
            (provider, profile_id.as_deref()),
            (is_model, !is_model),
            option_id,
            value.trim(),
            cx,
        );
        Self::notify_workspace_windows(&canonical_cwd, cx);
        true
    }
}

fn provider_models(cwd: &Path, provider: ProviderId, cx: &App) -> ProviderModelsDto {
    let menu = ModelCatalog::menu(provider, cx);
    let (preferred_model, preferred_config) = cx
        .try_global::<SharedAgentProfiles>()
        .map_or_default(|shared| {
            let config = &shared.config;
            (
                config
                    .preferred_model_for_workspace(cwd, provider)
                    .map(ToOwned::to_owned),
                config.preferred_config_for_workspace(cwd, provider),
            )
        });
    let models = menu
        .choices
        .into_iter()
        .map(|choice| ModelOptionDto {
            thinking: thinking_dtos(ModelCatalog::thinking_menu(provider, Some(&choice.id), cx)),
            id: choice.id,
            label: choice.label,
        })
        .collect();
    let known = ModelCatalog::thought_options(provider, preferred_model.as_deref(), cx);
    ProviderModelsDto {
        provider,
        models,
        default_thinking: thinking_dtos(ModelCatalog::thinking_menu(provider, None, cx)),
        preferred_thinking: preferred_thinking(&preferred_config, &known),
        preferred_model,
        error: menu.error,
    }
}

fn thinking_dtos(choices: Vec<ThinkingChoice>) -> Vec<ThinkingOptionDto> {
    choices.into_iter().map(ThinkingOptionDto::from).collect()
}

/// The thinking level in the workspace's `preferred` config: its entry for one of the `known`
/// thought options. `None` when the provider reported no thought options.
fn preferred_thinking(
    preferred: &BTreeMap<String, String>,
    known: &[ConfigOption],
) -> Option<PilotThinking> {
    known.iter().find_map(|option| {
        let value = preferred.get(&option.id)?.trim();
        (!value.is_empty()).then(|| PilotThinking {
            option: option.id.clone(),
            value: value.to_owned(),
        })
    })
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use creso_agents::ConfigOption;
    use creso_pilot::PilotThinking;

    use super::preferred_thinking;

    fn option(id: &str) -> ConfigOption {
        ConfigOption {
            id: id.into(),
            category: Some("thought_level".into()),
            label: id.into(),
            current_value: String::new(),
            choices: Vec::new(),
        }
    }

    #[test]
    fn preferred_thinking_uses_a_known_option() {
        let preferred = BTreeMap::from([
            ("mode".to_owned(), "plan".to_owned()),
            ("effort".to_owned(), "high".to_owned()),
        ]);
        let expected = PilotThinking {
            option: "effort".into(),
            value: "high".into(),
        };
        let known = [option("reasoning_effort"), option("effort")];
        assert_eq!(preferred_thinking(&preferred, &known), Some(expected));
    }

    #[test]
    fn preferred_thinking_needs_known_options_and_a_value() {
        let preferred = BTreeMap::from([("effort".to_owned(), " ".to_owned())]);
        assert_eq!(preferred_thinking(&preferred, &[option("effort")]), None);
        let preferred = BTreeMap::from([("effort".to_owned(), "high".to_owned())]);
        assert_eq!(preferred_thinking(&preferred, &[]), None);
    }
}
