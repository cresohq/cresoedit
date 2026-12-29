//! Runs the scenarios in the editor.

use std::time::Duration;

use creso_agents::AgentProfilesConfig;
use creso_kit::TestAppContext;
use creso_ui_shared::agent_profiles::SharedAgentProfiles;
use creso_ui_shared::coalesced_writer::CoalescedWriter;

use crate::editor::AppChats as _;
use creso_chats::context::Cx;

/// The scenarios call the functions of the registry themselves.
pub(crate) use creso_chats::agent_registry::AgentRegistry;

pub(crate) struct Driver(TestAppContext);

impl Driver {
    pub(crate) fn new(profiles: AgentProfilesConfig) -> Self {
        let cx = TestAppContext::single();
        cx.update(|cx| {
            let (writer, _never_saved) = CoalescedWriter::new(drop::<AgentProfilesConfig>);
            cx.set_global(SharedAgentProfiles::new(profiles, writer));
        });
        Self(cx)
    }

    pub(crate) fn run<R>(&self, action: impl FnOnce(&mut Cx<'_>) -> R) -> R {
        self.0.update(|cx| action(&mut cx.chats()))
    }

    pub(crate) fn settle(&self) {
        self.0.run_until_parked();
    }

    pub(crate) fn pass(&self, time: Duration) {
        self.0.executor().advance_clock(time);
        self.settle();
    }
}
