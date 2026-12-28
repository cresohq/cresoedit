use creso_agents::AgentProfilesConfig;
use creso_kit::Global;
use tracing::warn;

use crate::coalesced_writer::CoalescedWriter;

/// Shared agent profiles and the writer that persists changes.
#[derive(Debug)]
pub struct SharedAgentProfiles {
    pub config: AgentProfilesConfig,
    writer: CoalescedWriter<AgentProfilesConfig>,
}

impl Global for SharedAgentProfiles {}

impl SharedAgentProfiles {
    /// Creates the shared profile state with its background writer.
    pub const fn new(
        config: AgentProfilesConfig,
        writer: CoalescedWriter<AgentProfilesConfig>,
    ) -> Self {
        Self { config, writer }
    }

    pub fn persist(&mut self, config: AgentProfilesConfig) {
        self.config = config;
        if self.writer.send(self.config.clone()).is_err() {
            warn!("Agent profile writer stopped");
        }
    }

    /// Closes once every profile change handed to the writer so far is saved (for quitting).
    pub fn flushed(&self) -> async_channel::Receiver<()> {
        self.writer.flush(None)
    }
}
