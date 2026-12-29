use creso_agents::{LocalSessionId, ProviderId};
use creso_kit::component::{
    ActiveTheme, Disableable, Sizable,
    button::{Button, ButtonVariants},
    menu::{DropdownMenu, PopupMenuItem},
};
use creso_kit::{Context, IntoElement, ParentElement, Styled, Window, div};
use creso_ui_agents::editor::AppChats as _;

use crate::{AgentPanelView, AgentSessionRef};
use crate::{Chat, ChatContext};
use creso_ui_agents::agent_registry::AgentRegistry;

impl AgentPanelView {
    pub(super) fn render_session_provider_control(
        &self,
        session: AgentSessionRef<'_>,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        let current = session.state.provider;
        let targets: Vec<_> = self
            .state
            .profiles
            .enabled_providers()
            .filter(|&provider| provider != current && Self::is_cli_installed(provider, cx))
            .collect();
        if targets.is_empty() {
            return div()
                .text_xs()
                .font_weight(creso_kit::FontWeight::SEMIBOLD)
                .text_color(cx.theme().foreground)
                .child(current.display_name())
                .into_any_element();
        }

        let local_id = session.state.local_id;
        let can_switch = session.state.can_switch_provider();
        let workspace = self.workspace.clone();
        Button::new(("session-provider-menu", local_id))
            .xsmall()
            .ghost()
            .label(format!("{} ▾", current.display_name()))
            .accessibility_label(tr!(
                "agents.providers.switch_provider_from",
                current = current.display_name()
            ))
            .disabled(!can_switch)
            .tooltip(if can_switch {
                tr!("agents.providers.switch_provider_your_next_message")
            } else {
                tr!("agents.shared.finish_the_current_turn_before")
            })
            .dropdown_menu(move |mut menu, _, _| {
                for &provider in &targets {
                    let workspace = workspace.clone();
                    menu = menu.item(PopupMenuItem::new(provider.display_name()).on_click(
                        move |_, window, cx| {
                            let _ = workspace.update(cx, |this, cx| {
                                this.switch_agent_provider(local_id, provider, window, cx);
                            });
                        },
                    ));
                }
                menu
            })
            .into_any_element()
    }
}

impl Chat {
    fn switch_agent_provider(
        &mut self,
        local_id: LocalSessionId,
        provider: ProviderId,
        window: &mut Window,
        cx: &mut ChatContext<'_>,
    ) {
        let cwd = self.bound_agent_cwd(cx);
        match AgentRegistry::switch_session_provider(&cwd, local_id, provider, &mut cx.chats()) {
            Ok(()) => self.focus_agent_prompt_input(window, cx),
            Err(error) => self.set_error(error.text()),
        }
        cx.notify();
    }
}
