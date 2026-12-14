//! Resolve enabled targets only when opening a chat.
use super::ExtensionSidebar;
use creso_extensions::addons::AddonRuntime;
impl ExtensionSidebar {
    pub(crate) fn target_offers(&self, window: u64) -> Vec<crate::agent_registry::targets::Offer> {
        let mut offers = Vec::new();
        for addon in self.addons.installed().iter().filter(|a| a.enabled) {
            if let Some(AddonRuntime::Extension(runtime)) = &addon.runtime {
                for target in &addon.manifest.execution_targets {
                    offers.push(crate::agent_registry::targets::Offer {
                        target: target.clone(),
                        program: runtime.session_program(),
                        registry: self.targets.clone(),
                        window,
                        extension: addon.manifest.id.clone(),
                    });
                }
            }
        }
        offers
    }
}
