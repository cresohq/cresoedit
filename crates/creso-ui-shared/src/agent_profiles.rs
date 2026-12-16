use creso_agents::AgentProfilesConfig;
use gpui_kit::Global;
use tracing::warn;

/// Shared agent profiles and the channel used to persist changes.
#[derive(Debug)]
pub struct SharedAgentProfiles {
    pub config: AgentProfilesConfig,
    writer: async_channel::Sender<AgentProfilesConfig>,
}

impl Global for SharedAgentProfiles {}

impl SharedAgentProfiles {
    /// Creates the shared profile state with its background writer.
    pub const fn new(
        config: AgentProfilesConfig,
        writer: async_channel::Sender<AgentProfilesConfig>,
    ) -> Self {
        Self { config, writer }
    }

    pub fn persist(&mut self, config: AgentProfilesConfig) {
        self.config = config;
        if self.writer.try_send(self.config.clone()).is_err() {
            warn!("Agent profile writer stopped");
        }
    }
}
