//! The timer of planned messages.

use std::time::Duration;

use crate::context::Cx;

use super::AgentRegistry;
use super::runtime::WorkspaceAgentRuntime;

impl AgentRegistry {
    /// Starts a timer while any workspace has planned messages. They are sent while the program
    /// runs, also when no window shows the workspace.
    pub fn ensure_timer_running(cx: &mut Cx<'_>) {
        let Some(registry) = cx.try_global::<Self>() else {
            return;
        };
        if registry.timer_task.is_some()
            || !registry
                .workspaces
                .values()
                .any(WorkspaceAgentRuntime::has_scheduled_prompts)
        {
            return;
        }
        let task = cx.spawn(async move |cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let keep_going = cx.update(Self::send_due_prompts);
                if !keep_going {
                    break;
                }
            }
        });
        cx.update_global::<Self, _>(|registry, _| registry.timer_task = Some(task));
    }

    fn send_due_prompts(cx: &mut Cx<'_>) -> bool {
        Self::drain_due_scheduled_prompts(cx);
        let Some(registry) = cx.try_global::<Self>() else {
            return false;
        };
        let needs_timer = registry
            .workspaces
            .values()
            .any(WorkspaceAgentRuntime::has_scheduled_prompts);
        if !needs_timer {
            cx.update_global::<Self, _>(|registry, _| registry.timer_task = None);
            return false;
        }
        true
    }
}
