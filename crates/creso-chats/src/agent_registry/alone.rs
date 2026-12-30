//! What one chat does in its own way, and its subagents with it.

use std::path::Path;
use std::sync::Arc;

use creso_agents::LocalSessionId;
use tracing::debug;

use super::AgentRegistry;
use crate::agent_panel::state::alone::Asks;
use crate::context::Cx;

impl AgentRegistry {
    /// The agent told what it offers: sets what the chat was started with.
    pub(super) fn set_on_connect(cwd: &Path, local_id: LocalSessionId, cx: &mut Cx<'_>) {
        cx.update_global::<Self, _>(|reg, _| {
            let session = reg
                .workspaces
                .get_mut(cwd)
                .and_then(|runtime| runtime.session_mut(local_id));
            let Some(session) = session else {
                return;
            };
            for (id, value) in session.take_on_connect() {
                let options = Arc::make_mut(&mut session.config_options);
                if let Some(option) = options.iter_mut().find(|option| option.id == id) {
                    option.current_value.clone_from(&value);
                }
                if let Err(err) = reg.hub.set_config_option(local_id, id, value) {
                    debug!(local_id, %err, "The agent did not hear what its chat starts with");
                }
            }
        });
    }

    /// The message that is sent next allows the agent everything.
    pub(crate) fn next_is_unasked(cwd: &Path, local_id: LocalSessionId, cx: &mut Cx<'_>) {
        Self::with_session_mut(cwd, local_id, cx, |chat| chat.next_asks = Asks::No);
    }

    /// The CLI of the chat starts in the environment of a terminal next time.
    pub(crate) fn use_terminal_environment(
        cwd: &Path,
        local_id: LocalSessionId,
        environment: Vec<(String, String)>,
        cx: &mut Cx<'_>,
    ) {
        Self::with_session_mut(cwd, local_id, cx, |chat| {
            chat.use_terminal_environment(environment);
        });
    }

    /// A later message can withdraw the permission a subagent started with, never grant it.
    pub(super) fn allow_child_as_parent(cwd: &Path, local_id: LocalSessionId, cx: &mut Cx<'_>) {
        cx.update_global::<Self, _>(|reg, _| {
            let runtime = reg.workspaces.get_mut(cwd)?;
            let link = runtime.session(local_id)?.delegation.child.as_ref();
            let link = link?;
            let allowed = !link.read_only
                && runtime
                    .session_by_chat_id(&link.parent_chat_id)
                    .is_some_and(|parent| parent.unasked.is_some());
            let child = runtime.session_mut(local_id)?;
            if !allowed && child.unasked.is_some() {
                child.unasked = None;
            }
            Some(())
        });
    }

    /// Shows what a subagent was allowed in the chat it works for.
    pub(super) fn note_allowed_child(cwd: &Path, local_id: LocalSessionId, cx: &mut Cx<'_>) {
        cx.update_global::<Self, _>(|reg, _| {
            let runtime = reg.workspaces.get_mut(cwd)?;
            let child = runtime.session(local_id)?;
            let parent = child.delegation.child.as_ref()?.parent_chat_id.clone();
            let child = runtime.session_mut(local_id)?.unasked.as_mut()?;
            let allowed = std::mem::take(child).last;
            let parent = runtime.session_by_chat_id(&parent)?.local_id;
            let shown = runtime.session_mut(parent)?.unasked.as_mut()?;
            for what in allowed {
                shown.note(&what);
            }
            Some(())
        });
    }
}
