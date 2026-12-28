//! The chat header's delegation switch: whether this chat's agent may hand subtasks to the
//! agents allowed in Settings → Delegation. Without any usable allowed agent it says so and
//! opens those settings instead.

use creso_kit::component::{
    Sizable,
    button::{Button, ButtonVariants},
};
use creso_kit::{Context, IntoElement};

use creso_agents::AgentProfilesConfig;
use creso_agents::creso_mcp::delegation::resolve_targets;
use creso_core::agent_delegation::AgentDelegationSettings;

use crate::agent_panel::{AgentPanelView, AgentSessionRef};

/// Whether an allowed agent resolves against the configured providers and profiles.
fn has_usable_targets(settings: &AgentDelegationSettings, profiles: &AgentProfilesConfig) -> bool {
    !resolve_targets(settings, profiles).is_empty()
}

impl AgentPanelView {
    /// The switch, or `None` when delegation is off in Settings or the chat cannot delegate
    /// (a read-only preview, a chat on another machine or target).
    pub(super) fn render_delegation_switch(
        &self,
        session: AgentSessionRef<'_>,
        cx: &Context<'_, Self>,
    ) -> Option<impl IntoElement> {
        let state = session.state;
        let settings = self.state.config.delegation.settings()?;
        if state.is_read_only()
            || state.target.is_some()
            || creso_ssh::RemotePath::parse(&state.cwd).is_some()
        {
            return None;
        }
        if !has_usable_targets(settings, &self.state.profiles) {
            return Some(
                Button::new("chat-delegation-switch")
                    .xsmall()
                    .ghost()
                    .label(tr!("agents.delegation.delegation_no_agents"))
                    .tooltip(tr!("agents.delegation.no_agents_are_set_up_to"))
                    .on_click(self.workspace_listener(|this, _, window, cx| {
                        this.open_delegation_settings(window, cx);
                    })),
            );
        }
        let enabled = state.delegation.enabled;
        let local_id = state.local_id;
        let button = Button::new("chat-delegation-switch")
            .xsmall()
            .label(if enabled {
                tr!("agents.delegation.delegation_on")
            } else {
                tr!("agents.delegation.delegation_off")
            })
            .tooltip(if enabled {
                tr!("agents.delegation.this_chats_agent_may_hand_subtasks")
            } else {
                tr!("agents.delegation.let_this_chats_agent_hand_subtasks")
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
