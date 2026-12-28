//! Hooks that fill the agent chats for the scenarios of every platform (`perf_harness`).

use std::sync::Arc;

use creso_agents::{AgentRunState, ChatMessage, ChatMessageRole};
use creso_kit::component::text::TextViewState;
use creso_kit::{App, BorrowAppContext as _, Context, WeakEntity};

use super::{AgentPanelView, AgentSessionState};
use creso_ui_agents::agent_registry::AgentRegistry;

impl AgentPanelView {
    /// Adds `count` idle, disconnected chats to this window's project, with the first selected.
    ///
    /// Returns `false` when the panel is not attached to a project or no provider is enabled.
    pub(crate) fn add_idle_chats_for_perf(
        &mut self,
        count: usize,
        cx: &mut Context<'_, Self>,
    ) -> bool {
        let Some(cwd) = self.state.attached_cwd.clone() else {
            return false;
        };
        let Some(provider) = self.state.profiles.enabled_providers().next() else {
            return false;
        };
        let first_chat = cx.update_global::<AgentRegistry, _>(|registry, _| {
            let mut first_chat = None;
            for index in 0..count {
                let runtime = registry.ensure_workspace_mut(&cwd, false);
                let chat_id = runtime.alloc_chat_id(provider);
                first_chat.get_or_insert_with(|| chat_id.clone());
                let local_id = 900_000 + u64::try_from(index).unwrap_or_default();
                let mut session = AgentSessionState::new(
                    local_id,
                    chat_id,
                    cwd.clone(),
                    provider,
                    None,
                    None,
                    format!("Chat number {index}"),
                );
                session.run_state = AgentRunState::Idle;
                session.hub_connected = false;
                runtime.sessions.push(session);
                registry.session_index.insert(local_id, cwd.clone());
            }
            first_chat
        });
        self.reconcile_visible_chats(cx);
        self.state.active_chat_id = first_chat;
        cx.notify();
        true
    }

    /// Appends `count` replies to every chat of this window's project: the first names the
    /// chat, the others are long filler.
    pub(crate) fn add_replies_to_chats_for_perf(&self, count: usize, cx: &mut Context<'_, Self>) {
        self.add_filler_to_chats_for_perf(count, &"Filler line of a long reply.\n".repeat(20), cx);
    }

    /// Like [`Self::add_replies_to_chats_for_perf`] with replies too long to be parsed in the
    /// frame that draws them, so the timeline holds their Markdown.
    pub(crate) fn add_long_replies_for_perf(&self, count: usize, cx: &mut Context<'_, Self>) {
        let section = "A paragraph of a long reply.\n\n```rust\nfn step() {}\n```\n\n| a | b |\n\
                       |---|---|\n| 1 | 2 |\n\n";
        self.add_filler_to_chats_for_perf(count, &section.repeat(60), cx);
    }

    /// The Markdown of long replies that the shown chat holds.
    pub(crate) fn held_markdown_for_perf(&self, cx: &App) -> Vec<WeakEntity<TextViewState>> {
        let Some(session) = (self.active_agent_session_id(cx))
            .and_then(|local_id| self.agent_session_ref(local_id, cx))
        else {
            return Vec::new();
        };
        (session.state.messages.iter())
            .flat_map(|message| session.ui.timeline.markdown_states(message.id))
            .map(|(_, state)| state.downgrade())
            .collect()
    }

    fn add_filler_to_chats_for_perf(&self, count: usize, filler: &str, cx: &mut Context<'_, Self>) {
        let Some(cwd) = self.state.attached_cwd.clone() else {
            return;
        };
        cx.update_global::<AgentRegistry, _>(|registry, _| {
            let runtime = registry.ensure_workspace_mut(&cwd, false);
            for session in &mut runtime.sessions {
                for index in 0..count {
                    let id = u64::try_from(session.messages.len()).unwrap_or_default();
                    let text = if index == 0 {
                        format!("A reply in {}", session.title)
                    } else {
                        filler.to_owned()
                    };
                    session.messages.push(Arc::new(ChatMessage {
                        id,
                        role: ChatMessageRole::Assistant,
                        text,
                        thinking: String::new(),
                        tool_calls: Vec::new(),
                        context_chips: Vec::new(),
                        checkpoint: None,
                        plan: None,
                        is_streaming: false,
                        created_at_secs: None,
                        provider: None,
                    }));
                }
            }
        });
    }
}
