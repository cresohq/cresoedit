//! The tip above the message field of a new chat: one prompt to try, chosen by
//! [`creso_core::chat_tips`]. Clicking it fills the message field, **×** turns tips off, and it
//! goes away as soon as the user writes something.

use creso_agents::ProviderId;
use creso_core::chat_tips::{TipContext, main_language};
use creso_core::language_addons::AddonSpec;
use creso_kit::assets::IconName as LucideIcon;
use creso_kit::component::button::{Button, ButtonVariants as _};
use creso_kit::component::{ActiveTheme as _, Icon, Sizable as _};
use creso_kit::{
    Context, Div, InteractiveElement as _, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, div, px,
};

use crate::{AgentPanelView, AgentSessionRef};
use crate::{Chat, ChatContext};
use creso_chats_client::protocol::StartChat;

/// The tip this window shows, and the new chat it belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ShownTip {
    chat_id: String,
    prompt: SharedString,
}

impl AgentPanelView {
    /// The tip of a chat without messages, `None` otherwise.
    pub(super) fn render_chat_tip(
        &self,
        session: AgentSessionRef<'_>,
        cx: &Context<'_, Self>,
    ) -> Option<Div> {
        let tip = self.state.chat_tip.as_ref()?;
        if tip.chat_id != session.state.chat_id
            || !session.state.is_unused()
            || !self.state.config.chat_tips.is_shown()
        {
            return None;
        }
        let theme = cx.theme();
        let prompt = tip.prompt.clone();
        let hover = theme.foreground;
        Some(
            div()
                .flex()
                .items_center()
                .gap_1p5()
                .px_2()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(Icon::new(LucideIcon::Lightbulb).xsmall().flex_none())
                .child(
                    div()
                        .id("agent-chat-tip")
                        .debug_selector(|| String::from("agent-chat-tip"))
                        .min_w(px(0.0))
                        .cursor_pointer()
                        .hover(move |style| style.text_color(hover))
                        .child(tr!("agents.chat_tip.try", prompt))
                        .on_click(self.workspace_listener(move |ws, _, window, cx| {
                            let input = ws.agent_state(cx).prompt_input.clone();
                            input.update(cx, |input, cx| {
                                input.set_value(prompt.clone(), window, cx);
                            });
                            ws.update_agent_state(cx, |agents| agents.chat_tip = None);
                            ws.focus_agent_prompt_input(window, cx);
                        })),
                )
                .child(
                    div()
                        .flex_none()
                        .debug_selector(|| String::from("agent-chat-tip-off"))
                        .child(
                            Button::new("agent-chat-tip-off")
                                .xsmall()
                                .ghost()
                                .icon(Icon::new(LucideIcon::X).xsmall())
                                .tooltip(tr!("agents.chat_tip.turn_off_tips_in_new_chats"))
                                .on_click(self.workspace_listener(|ws, _, window, cx| {
                                    ws.turn_off_chat_tips(cx);
                                    ws.focus_agent_prompt_input(window, cx);
                                })),
                        ),
                ),
        )
    }
}

/// Starts a chat the user asked for with nothing to put into it yet, so it may show a tip.
pub(crate) fn start_empty_chat(
    ws: &Chat,
    provider: ProviderId,
    window: &Window,
    cx: &mut ChatContext<'_>,
) {
    let previous = ws.agent_state(cx).active_chat_id.clone();
    // An unused chat is replaced by the new one, which then takes over its tip.
    let replaces_unused = ws
        .active_agent_session_id(cx)
        .and_then(|id| ws.agent_session(id, cx))
        .is_some_and(super::super::ChatCopy::is_unused);
    ws.start_selected_chat(
        StartChat::new(provider),
        window,
        cx,
        move |ws, chat_id, _, cx| {
            let state = ws.agent_state(cx);
            if !state.prompt_input.read(cx).value().is_empty() {
                return;
            }
            let carried = state
                .chat_tip
                .as_ref()
                .filter(|tip| replaces_unused && previous.as_ref() == Some(&tip.chat_id))
                .map(|tip| tip.prompt.clone());
            show_chat_tip(ws, chat_id.to_owned(), provider, carried, cx);
        },
    );
}

/// Shows `carried`, or else today's tip, in the new chat `chat_id`.
fn show_chat_tip(
    ws: &mut Chat,
    chat_id: String,
    provider: ProviderId,
    carried: Option<SharedString>,
    cx: &mut ChatContext<'_>,
) {
    let Some(prompt) = carried.or_else(|| take_chat_tip(ws, provider, cx)) else {
        return;
    };
    ws.update_agent_state(cx, |agents| {
        agents.chat_tip = Some(ShownTip { chat_id, prompt });
    });
}

/// Takes today's tip from the settings and saves that it was shown.
fn take_chat_tip(
    ws: &mut Chat,
    provider: ProviderId,
    cx: &mut ChatContext<'_>,
) -> Option<SharedString> {
    let today = jiff::ZonedDateTime::now().date().to_string();
    if !ws.config().chat_tip_due(&today) {
        return None;
    }
    let missing_language = main_language(ws.project_files().iter().map(|file| file.language))
        .filter(|language| {
            AddonSpec::for_language(*language).is_some() && !ws.language_installed(*language)
        })
        .map(creso_core::LanguageId::display_name);
    let reviewer = ws
        .config()
        .agent_delegation
        .targets
        .iter()
        .filter(|target| target.enabled)
        .filter_map(|target| ProviderId::parse(&target.provider))
        .find(|target| *target != provider)
        .map(ProviderId::display_name);
    let tip = ws.config_mut().take_chat_tip(
        &today,
        &TipContext {
            missing_language,
            reviewer,
        },
    )?;
    ws.save_config(cx);
    Some(tip.into())
}

#[cfg(feature = "test-support")]
impl Chat {
    /// Shows today's tip in the new chat `chat_id` (`perf_harness`).
    pub fn show_chat_tip_for_perf(
        &mut self,
        chat_id: String,
        provider: ProviderId,
        cx: &mut ChatContext<'_>,
    ) {
        show_chat_tip(self, chat_id, provider, None, cx);
    }
}
