//! Runs the scenarios without a window.

use std::time::Duration;

use creso_agents::AgentProfilesConfig;

use crate::context::Cx;
use crate::testing::TestHost;

/// The scenarios call the functions of the registry themselves.
pub(crate) use creso_chats::agent_registry::AgentRegistry;

pub(crate) struct Driver(TestHost);

impl Driver {
    pub(crate) fn new(profiles: AgentProfilesConfig) -> Self {
        Self(TestHost::with_profiles(Some(profiles)))
    }

    pub(crate) fn run<R>(&self, action: impl FnOnce(&mut Cx<'_>) -> R) -> R {
        self.0.update(action)
    }

    pub(crate) fn settle(&self) {
        self.0.run_until_parked();
    }

    pub(crate) fn pass(&self, time: Duration) {
        self.0.advance_clock(time);
        self.settle();
    }
}

#[path = "scenarios/import.rs"]
mod import;
