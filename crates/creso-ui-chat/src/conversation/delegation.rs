//! The chat header's delegation switch, an icon: whether this chat's agent may hand subtasks to the
//! agents allowed in Settings → Delegation. Without any usable allowed agent it says so and
//! opens those settings instead.

use creso_kit::assets::IconName as LucideIcon;
use creso_kit::component::{
    ActiveTheme as _, Icon, Sizable,
    button::{Button, ButtonVariants},
};
use creso_kit::{
    Context, InteractiveElement as _, IntoElement, ParentElement as _, Styled as _, div,
    prelude::FluentBuilder as _, rems,
};

use creso_agents::AgentProfilesConfig;
use creso_agents::creso_mcp::delegation::resolve_targets;
use creso_core::agent_delegation::AgentDelegationSettings;

use crate::{AgentPanelView, AgentSessionRef};

/// What the switch shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DelegationSwitch {
    Off,
    On,
    /// No allowed agent is usable, whatever the chat has chosen.
    NoAgents,
}

impl DelegationSwitch {
    const fn of(usable_agents: bool, enabled: bool) -> Self {
        match (usable_agents, enabled) {
            (false, _) => Self::NoAgents,
            (true, false) => Self::Off,
            (true, true) => Self::On,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Off => tr!("agents.delegation.delegation_off"),
            Self::On => tr!("agents.delegation.delegation_on"),
            Self::NoAgents => tr!("agents.delegation.delegation_no_agents"),
        }
    }

    /// The state, then what it means.
    fn tooltip(self) -> String {
        let explanation = match self {
            Self::Off => tr!("agents.delegation.let_this_chats_agent_hand_subtasks"),
            Self::On => tr!("agents.delegation.this_chats_agent_may_hand_subtasks"),
            Self::NoAgents => tr!("agents.delegation.no_agents_are_set_up_to"),
        };
        format!("{}\n{explanation}", self.label())
    }

    /// Whether a click turns delegation on or off for the chat, or `None` when it opens the
    /// settings instead.
    const fn enables_on_click(self) -> Option<bool> {
        match self {
            Self::Off => Some(true),
            Self::On => Some(false),
            Self::NoAgents => None,
        }
    }
}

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
        let settings = self.state.config.delegation.settings();
        let settings = self.state.delegation(settings, cx)?;
        if state.is_read_only()
            || state.target.is_some()
            || creso_ssh::RemotePath::parse(&state.cwd).is_some()
        {
            return None;
        }
        let usable = has_usable_targets(settings, self.state.chat_profiles(cx));
        let switch = DelegationSwitch::of(usable, state.delegation.enabled);
        let chat_key = state.chat_key;
        let button = Button::new("chat-delegation-switch")
            .xsmall()
            .icon(Icon::new(LucideIcon::Workflow).xsmall())
            .accessibility_label(switch.label())
            .tooltip(switch.tooltip())
            .map(|button| match switch {
                DelegationSwitch::On => button.primary(),
                DelegationSwitch::Off | DelegationSwitch::NoAgents => button.ghost(),
            })
            .on_click(self.workspace_listener(move |this, _, window, cx| {
                match switch.enables_on_click() {
                    Some(enable) => this.set_agent_chat_delegation(chat_key, enable, cx),
                    None if this.says_set_up_there(cx) => {}
                    None => this.open_delegation_settings(window, cx),
                }
            }));
        Some(
            div()
                .debug_selector(|| "chat-delegation-switch".into())
                .relative()
                .flex_shrink_0()
                .child(button)
                .when(switch == DelegationSwitch::NoAgents, |slot| {
                    // A mark on the icon, so the state does not depend on telling colors apart.
                    slot.child(
                        div()
                            .absolute()
                            .top(rems(0.125))
                            .right(rems(0.125))
                            .size(rems(0.375))
                            .rounded_full()
                            .bg(cx.theme().warning),
                    )
                }),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::DelegationSwitch::{self, NoAgents, Off, On};

    #[test]
    fn the_switch_names_its_state_first_and_a_click_changes_it() {
        // Usable agents, enabled in the chat.
        let cases = [
            ((true, false), Off, "Delegation off", Some(true)),
            ((true, true), On, "Delegation on", Some(false)),
            ((false, false), NoAgents, "Delegation: no agents", None),
            // Without agents the chat's own choice does not matter.
            ((false, true), NoAgents, "Delegation: no agents", None),
        ];
        for ((usable, enabled), expected, label, click) in cases {
            let switch = DelegationSwitch::of(usable, enabled);
            assert_eq!(switch, expected, "usable {usable}, enabled {enabled}");
            assert_eq!(switch.label(), label);
            assert_eq!(switch.enables_on_click(), click, "{label}");
            let tooltip = switch.tooltip();
            let explanation = tooltip.strip_prefix(label).unwrap_or_default();
            assert!(explanation.trim().len() > 20, "{label}: {tooltip}");
        }
    }
}
