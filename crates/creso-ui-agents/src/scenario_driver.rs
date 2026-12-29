//! Runs the scenarios in the editor.

use std::time::Duration;

use creso_agents::AgentProfilesConfig;
use creso_kit::TestAppContext;

use crate::editor::AppChats as _;
use creso_chats::context::Cx;
use creso_chats::editors::Editors;

/// The scenarios call the functions of the registry themselves.
pub(crate) use creso_chats::agent_registry::AgentRegistry;

pub(crate) struct Driver(TestAppContext);

impl Driver {
    pub(crate) fn new(profiles: AgentProfilesConfig) -> Self {
        let cx = TestAppContext::single();
        cx.update(|cx| {
            let editors = Editors::without_editor(Some(profiles));
            let cx: &mut Cx<'_> = &mut cx.chats();
            cx.set_global(editors);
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
