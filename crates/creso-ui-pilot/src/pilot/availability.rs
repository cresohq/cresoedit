//! Which of a run's providers can start: enabled in Settings → Agents and installed.

use creso_pilot::{ProviderAvailability, ProviderBlock};
use gpui_kit::{App, Context};

use super::project::PilotProject;
use crate::automation;
use creso_ui_shared::agent_profiles::SharedAgentProfiles;

impl PilotProject {
    /// Starts CLI detection and, while a provider is not checked yet (it would count as not
    /// installed), calls [`Self::start_agent`] again once detection finishes. Returns whether it
    /// waits.
    pub(super) fn wait_for_clis(&self, from: usize, cx: &mut Context<'_, Self>) -> bool {
        let Some(detected) = automation::host(cx).and_then(|host| host.wait_for_cli_detection(cx))
        else {
            return false;
        };
        let issue = self.current.as_ref().map(|run| run.issue.number);
        cx.spawn(async move |this, cx| {
            let _ = detected.recv().await;
            let _ = this.update(cx, |pilot, cx| {
                if pilot.current.as_ref().map(|run| run.issue.number) == issue {
                    pilot.start_agent(from, cx);
                }
            });
        })
        .detach();
        true
    }

    /// Marks providers that are disabled or not installed as unavailable for this round.
    pub(super) fn refresh_availability(&mut self, cx: &App) {
        let profiles = cx.try_global::<SharedAgentProfiles>().map(|p| &p.config);
        let host = automation::host(cx);
        let Some(run) = self.current.as_mut() else {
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
