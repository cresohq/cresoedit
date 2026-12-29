use creso_agents::ProviderId;
use creso_chats_client::copy::ChatKey;
use creso_kit::component::{
    ActiveTheme, Disableable, Sizable,
    button::{Button, ButtonVariants},
    menu::{DropdownMenu, PopupMenuItem},
};
use creso_kit::{Context, IntoElement, ParentElement, Styled, Window, div};

use crate::{AgentPanelView, AgentSessionRef};
use crate::{Chat, ChatContext};
use creso_chats_client::protocol::ChatAction;

impl AgentPanelView {
    pub(super) fn render_session_provider_control(
        &self,
        session: AgentSessionRef<'_>,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        let current = session.state.provider;
        let targets: Vec<_> = self
            .state
            .chat_profiles(cx)
            .enabled_providers()
            .filter(|&provider| provider != current && self.is_cli_installed(provider, cx))
            .collect();
        if targets.is_empty() {
            return div()
                .text_xs()
                .font_weight(creso_kit::FontWeight::SEMIBOLD)
                .text_color(cx.theme().foreground)
                .child(current.display_name())
                .into_any_element();
        }

        let chat_key = session.state.chat_key;
        let can_switch = session.state.can_switch_provider();
        let workspace = self.workspace.clone();
        Button::new(("session-provider-menu", chat_key.number()))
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
                            let _ = workspace.update(cx, |_, cx| {
                                Chat::switch_agent_provider(chat_key, provider, window, cx);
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
        chat_key: ChatKey,
        provider: ProviderId,
        window: &Window,
        cx: &mut ChatContext<'_>,
    ) {
        let action = ChatAction::SwitchProvider { provider };
        cx.act_in(window, chat_key, action, |this, answer, window, cx| {
            match answer {
                Ok(_) => this.focus_agent_prompt_input(window, cx),
                Err(error) => this.set_error(error.text()),
            }
            cx.notify();
        });
    }
}
