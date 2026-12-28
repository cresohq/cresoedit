//! Which of a run's providers can start: enabled in Settings → Providers and installed.

use creso_kit::{App, Context};
use creso_pilot::{ProviderAvailability, ProviderBlock};

use super::project::PilotProject;
use crate::automation;
use creso_ui_shared::agent_profiles::SharedAgentProfiles;

impl PilotProject {
    /// Starts CLI detection and, while a provider is not checked yet (it would count as not
    /// installed), calls [`Self::start_agent`] again once detection finishes. Returns whether it
    /// waits.
    ///
    /// The deferred start only happens for the same run (its generation) while its agent is
    /// still due to start: a run stopped meanwhile, or a later run of the same issue, starts
    /// nothing twice.
    pub(super) fn wait_for_clis(
        &self,
        issue: u64,
        from: usize,
        conflict: bool,
        cx: &mut Context<'_, Self>,
    ) -> bool {
        let Some(detected) = automation::host(cx).and_then(|host| host.wait_for_cli_detection(cx))
        else {
            return false;
        };
        let generation = self.fleet.run(issue).map(|run| run.generation);
        cx.spawn(async move |this, cx| {
            let _ = detected.recv().await;
            let _ = this.update(cx, |pilot, cx| {
                let same_run = pilot.fleet.run(issue).is_some_and(|run| {
                    Some(run.generation) == generation && run.step.agent_running()
                });
                if same_run && pilot.runs.contains_key(&issue) {
                    pilot.start_agent(issue, from, conflict, cx);
                }
            });
        })
        .detach();
        true
    }

    /// Marks the run's providers that are disabled or not installed as unavailable for this
    /// round.
    pub(super) fn refresh_availability(&mut self, issue: u64, cx: &App) {
        let profiles = cx.try_global::<SharedAgentProfiles>().map(|p| &p.config);
        let host = automation::host(cx);
        let Some(run) = self.runs.get_mut(&issue) else {
            return;
        };
        let slots = run.availability.iter_mut().zip(run.blocks.iter_mut());
        for (entry, (slot, block)) in run.providers.iter().zip(slots) {
            let reason = if !profiles.is_some_and(|p| p.is_provider_enabled(entry.provider)) {
                Some(ProviderBlock::Disabled)
            } else if !host.is_some_and(|host| host.is_installed(entry.provider, cx)) {
                Some(ProviderBlock::NotInstalled)
            } else {
                None
            };
            if reason.is_some() {
                *slot = ProviderAvailability::Unavailable;
                *block = reason;
            }
        }
    }
}
