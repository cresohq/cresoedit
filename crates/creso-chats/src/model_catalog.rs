//! Models and thinking levels per provider for the pickers of the Pilot and the settings.
//!
//! Fetched from each CLI once per app session (on first use) and merged with what open chats
//! reported. Nothing is hard-coded.

use std::collections::HashMap;

use crate::context::{Cx, ReadCx};
use creso_agents::thinking::{
    ThinkingChoice, keep_model_efforts, model_thought_options, thinking_choices,
};
use creso_agents::{ConfigOption, ModelInfo, ProviderId, probe_models};

use crate::agent_registry::{AgentRegistry, SharedCliState};
pub use creso_chats_client::models::{ModelChoice, ModelFetch, ModelMenu, model_choices};

/// Fetched model lists by provider.
#[derive(Debug, Default)]
pub struct ModelCatalog {
    by_provider: HashMap<ProviderId, ModelFetch>,
}

/// Callbacks waiting for a provider's list to finish loading. Kept apart from [`ModelCatalog`]
/// so registering one does not rebuild the views that read the catalog.
#[derive(Default)]
pub struct CatalogWaiters(Vec<Waiter>);

impl std::fmt::Debug for CatalogWaiters {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("CatalogWaiters")
            .finish_non_exhaustive()
    }
}

/// A callback for a provider's list.
type Waiter = (ProviderId, Box<dyn FnOnce(&mut Cx<'_>)>);

impl ModelCatalog {
    /// What is known about the models of each provider.
    pub(crate) fn all(&self) -> impl Iterator<Item = (ProviderId, &ModelFetch)> {
        self.by_provider
            .iter()
            .map(|(provider, models)| (*provider, models))
    }

    /// Starts fetching `provider`'s models unless they are loaded or loading.
    pub fn ensure(provider: ProviderId, cx: &mut Cx<'_>) {
        let state = cx
            .try_global::<Self>()
            .and_then(|catalog| catalog.by_provider.get(&provider));
        if matches!(state, Some(ModelFetch::Loading | ModelFetch::Ready(_))) {
            return;
        }
        let Some(profiles) = cx.profiles().cloned() else {
            return;
        };
        let Some(binary) = SharedCliState::resolve_binary(provider, &profiles, cx) else {
            return;
        };
        // The catalog lists the cloud models; Ollama chats list their own models.
        let profile = profiles
            .active_profile(provider)
            .filter(|profile| !profile.is_model_server())
            .or_else(|| {
                profiles
                    .profiles_for(provider)
                    .into_iter()
                    .find(|profile| profile.is_default)
            })
            .cloned();
        Self::set(provider, ModelFetch::Loading, cx);
        let task = cx.background_executor().spawn(async move {
            probe_models(provider, &binary, profile.as_ref()).map_err(|err| err.to_string())
        });
        cx.spawn(async move |cx| {
            let result = task.await;
            cx.update(|cx| {
                let state = match result {
                    Ok(probed) => ModelFetch::Ready(probed),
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

    /// Fetches `provider`'s models if needed and runs `done` once the list is ready, failed, or
    /// could not be fetched. `done` never runs inside this call, so it may update the entity that
    /// is being updated here.
    pub fn when_settled(
        provider: ProviderId,
        cx: &mut Cx<'_>,
        done: impl FnOnce(&mut Cx<'_>) + 'static,
    ) {
        Self::ensure(provider, cx);
        if !Self::is_loading(provider, cx) {
            cx.defer(done);
            return;
        }
        if !cx.has_global::<CatalogWaiters>() {
            cx.set_global(CatalogWaiters::default());
        }
        cx.update_global::<CatalogWaiters, _>(|waiters, _| {
            waiters.0.push((provider, Box::new(done)));
        });
    }

    /// Records the fetch state of `provider`'s list and tells who waits for it.
    pub fn set(provider: ProviderId, state: ModelFetch, cx: &mut Cx<'_>) {
        if !cx.has_global::<Self>() {
            cx.set_global(Self::default());
        }
        let settled = !matches!(state, ModelFetch::Loading);
        cx.update_global::<Self, _>(|catalog, _| {
            catalog.by_provider.insert(provider, state);
        });
        let waiting = cx
            .try_global::<CatalogWaiters>()
            .is_some_and(|waiters| waiters.0.iter().any(|(p, _)| *p == provider));
        if !settled || !waiting {
            return;
        }
        let ready = cx.update_global::<CatalogWaiters, _>(|waiters, _| {
            let (ready, rest) = std::mem::take(&mut waiters.0)
                .into_iter()
                .partition::<Vec<_>, _>(|(p, _)| *p == provider);
            waiters.0 = rest;
            ready
        });
        for (_, done) in ready {
            done(cx);
        }
    }

    /// Fetched models plus those open chats of `provider` reported (read when a menu opens).
    pub fn menu(provider: ProviderId, cx: &ReadCx<'_>) -> ModelMenu {
        let fetched = cx
            .try_global::<Self>()
            .and_then(|catalog| catalog.by_provider.get(&provider));
        let (models, loading, error): (&[ModelInfo], bool, Option<String>) = match fetched {
            Some(ModelFetch::Ready(probed)) => (&probed.models, false, None),
            Some(ModelFetch::Loading) => (&[], true, None),
            Some(ModelFetch::Failed(err)) => (&[], false, Some(err.clone())),
            None => (&[], false, None),
        };
        let profiles = cx.profiles();
        let sessions = cx
            .try_global::<AgentRegistry>()
            .into_iter()
            .flat_map(|registry| registry.workspaces.values())
            .flat_map(|runtime| runtime.sessions.iter())
            .filter(|session| session.provider == provider)
            .filter(|session| {
                profiles.is_none_or(|p| !p.is_server_profile(session.profile_id.as_deref()))
            })
            .map(|session| (session.config_options.as_slice(), &session.models[..]));
        let choices = model_choices(std::iter::once((&[][..], models)).chain(sessions));
        ModelMenu {
            choices,
            loading,
            error,
        }
    }

    /// Thought options `provider` reported for `model` (`None` = default model): from the
    /// fetched list and open chats, without starting a CLI. Empty while nothing is known.
    pub fn thought_options(
        provider: ProviderId,
        model: Option<&str>,
        cx: &ReadCx<'_>,
    ) -> Vec<ConfigOption> {
        let probed = cx
            .try_global::<Self>()
            .and_then(|catalog| catalog.by_provider.get(&provider))
            .and_then(|fetch| match fetch {
                ModelFetch::Ready(probed) => Some(probed),
                ModelFetch::Loading | ModelFetch::Failed(_) => None,
            });
        let default_model = probed
            .and_then(|probed| probed.models.iter().find(|model| model.is_default))
            .map(|model| model.id.as_str());
        // Levels of chats on other models do not count for the default one.
        let model = model.or(default_model);
        let probe_source = probed.map(|probed| (default_model, probed.thought_options.as_slice()));
        let sessions = cx
            .try_global::<AgentRegistry>()
            .into_iter()
            .flat_map(|registry| registry.workspaces.values())
            .flat_map(|runtime| runtime.sessions.iter())
            .filter(|session| session.provider == provider)
            .map(|session| {
                (
                    session.selected_model.as_deref(),
                    session.config_options.as_slice(),
                )
            });
        let mut options: Vec<ConfigOption> =
            model_thought_options(probe_source.into_iter().chain(sessions), model)
                .into_iter()
                .cloned()
                .collect();
        let chosen = probed.and_then(|probed| {
            let mut models = probed.models.iter();
            models.find(|info| Some(info.id.as_str()) == model)
        });
        if let Some(chosen) = chosen {
            keep_model_efforts(&mut options, &chosen.efforts);
        }
        options
    }

    /// Thinking levels for a menu of `provider` with `model` (read when the menu opens).
    pub fn thinking_menu(
        provider: ProviderId,
        model: Option<&str>,
        cx: &ReadCx<'_>,
    ) -> Vec<ThinkingChoice> {
        thinking_choices(&Self::thought_options(provider, model, cx))
    }

    /// `true` while `provider`'s list is being fetched.
    pub fn is_loading(provider: ProviderId, cx: &ReadCx<'_>) -> bool {
        cx.try_global::<Self>()
            .and_then(|catalog| catalog.by_provider.get(&provider))
            .is_some_and(|fetch| matches!(fetch, ModelFetch::Loading))
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use creso_agents::ProviderId;

    use super::{ModelCatalog, ModelFetch};
    use crate::testing::TestHost;

    /// The option picker asks for the models inside an update of the workspace and updates the
    /// workspace again once they are settled (#762).
    #[test]
    fn when_settled_answers_after_the_call() {
        let failed = ModelFetch::Failed(String::from("no CLI"));
        for (case, state) in [("never fetched", None), ("failed", Some(failed))] {
            let calls = Rc::new(Cell::new(0));
            let seen = Rc::clone(&calls);
            let host = TestHost::new();
            host.update(|cx| {
                if let Some(state) = state {
                    ModelCatalog::set(ProviderId::Codex, state, cx);
                }
                ModelCatalog::when_settled(ProviderId::Codex, cx, move |_| {
                    seen.set(seen.get() + 1);
                });
                assert_eq!(calls.get(), 0, "{case}: inside the call");
            });
            host.run_until_parked();
            assert_eq!(calls.get(), 1, "{case}");
        }
    }
}
