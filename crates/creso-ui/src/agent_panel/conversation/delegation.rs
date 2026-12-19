//! The chat header's delegation switch: whether this chat's agent may hand subtasks to the
//! agents allowed in Settings → Agents → Delegation.

use gpui_kit::component::{
    Sizable,
    button::{Button, ButtonVariants},
};
use gpui_kit::{Context, IntoElement};

use crate::agent_panel::{AgentPanelView, AgentSessionRef};

impl AgentPanelView {
    /// The switch, or `None` when delegation is off in Settings or the chat cannot delegate
    /// (a read-only preview, a chat on another machine or target).
    pub(super) fn render_delegation_switch(
        &self,
        session: AgentSessionRef<'_>,
        cx: &Context<'_, Self>,
    ) -> Option<impl IntoElement> {
        let state = session.state;
        if !self.state.config.delegation.is_shown()
            || state.is_read_only()
            || state.target.is_some()
            || creso_ssh::RemotePath::parse(&state.cwd).is_some()
        {
            return None;
        }
        let enabled = state.delegation.enabled;
        let local_id = state.local_id;
        let button = Button::new("chat-delegation-switch")
            .xsmall()
            .label(if enabled {
                "Delegation on"
            } else {
                "Delegation off"
            })
            .tooltip(if enabled {
                "This chat's agent may hand subtasks to the agents allowed in Settings → Agents → Delegation. Click to turn it off."
            } else {
                "Let this chat's agent hand subtasks to the agents allowed in Settings → Agents → Delegation (applies from the next message)."
            })
            .on_click(self.workspace_listener(move |this, _, _, cx| {
                this.set_agent_chat_delegation(local_id, !enabled, cx);
            }));
        let _ = cx;
        Some(if enabled {
            button.primary()
        } else {
            button.ghost()
        })
    }
}
