//! Models per provider for the Pilot's model pickers, fetched from each CLI once per app
//! session (on first use) and merged with what open chats reported. Nothing is hard-coded.

use std::collections::HashMap;

use creso_agents::{ModelInfo, ProviderId, probe_models};
use gpui_kit::{App, BorrowAppContext, Global};

use super::choices::{ModelChoice, model_choices};
use crate::agent_registry::{AgentRegistry, SharedCliState};
use crate::app_state::SharedAgentProfiles;

/// Fetch state of one provider's model list.
#[derive(Debug, Clone)]
pub(crate) enum ModelFetch {
    Loading,
    Ready(Vec<ModelInfo>),
    Failed(String),
}

/// Fetched model lists by provider.
#[derive(Default)]
pub(crate) struct ModelCatalog {
    by_provider: HashMap<ProviderId, ModelFetch>,
}

impl Global for ModelCatalog {}

/// What a model menu shows.
pub(crate) struct ModelMenu {
    pub(crate) choices: Vec<ModelChoice>,
    pub(crate) loading: bool,
    pub(crate) error: Option<String>,
}

impl ModelCatalog {
    /// Starts fetching `provider`'s models unless they are loaded or loading.
    pub(crate) fn ensure(provider: ProviderId, cx: &mut App) {
        let state = cx
            .try_global::<Self>()
            .and_then(|catalog| catalog.by_provider.get(&provider));
        if matches!(state, Some(ModelFetch::Loading | ModelFetch::Ready(_))) {
            return;
        }
        let Some(profiles) = cx
            .try_global::<SharedAgentProfiles>()
            .map(|p| p.config.clone())
        else {
            return;
        };
        let Some(binary) = SharedCliState::resolve_binary(provider, &profiles, cx) else {
            return;
        };
        let profile = profiles.active_profile(provider).cloned();
        Self::set(provider, ModelFetch::Loading, cx);
        let task = cx.background_executor().spawn(async move {
            probe_models(provider, &binary, profile.as_ref()).map_err(|err| err.to_string())
        });
        cx.spawn(async move |cx| {
            let result = task.await;
            cx.update(|cx| {
                let state = match result {
                    Ok(models) => ModelFetch::Ready(models),
                    Err(err) => {
                        tracing::info!(%err, %provider, "Could not list the provider's models");
                        ModelFetch::Failed(err)
                    }
                };
                Self::set(provider, state, cx);
            });
        })
        .detach();
    }

    fn set(provider: ProviderId, state: ModelFetch, cx: &mut App) {
        if !cx.has_global::<Self>() {
            cx.set_global(Self::default());
        }
        cx.update_global::<Self, _>(|catalog, _| {
            catalog.by_provider.insert(provider, state);
        });
    }

    /// Fetched models plus those open chats of `provider` reported (read when a menu opens).
    pub(crate) fn menu(provider: ProviderId, cx: &App) -> ModelMenu {
        let fetched = cx
            .try_global::<Self>()
            .and_then(|catalog| catalog.by_provider.get(&provider));
        let (models, loading, error): (&[ModelInfo], bool, Option<String>) = match fetched {
            Some(ModelFetch::Ready(models)) => (models, false, None),
            Some(ModelFetch::Loading) => (&[], true, None),
            Some(ModelFetch::Failed(err)) => (&[], false, Some(err.clone())),
            None => (&[], false, None),
        };
        let sessions = cx
            .try_global::<AgentRegistry>()
            .into_iter()
            .flat_map(|registry| registry.workspaces.values())
            .flat_map(|runtime| runtime.sessions.iter())
            .filter(|session| session.provider == provider)
            .map(|session| (session.config_options.as_slice(), session.models.as_slice()));
        let choices = model_choices(std::iter::once((&[][..], models)).chain(sessions));
        ModelMenu {
            choices,
            loading,
            error,
        }
    }
}
