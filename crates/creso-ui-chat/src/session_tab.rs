//! One chat as a tab: in the dock's tab strip, above the chat of the agent view, and as a row of
//! its chat sidebar.

use std::time::SystemTime;

use crate::labels::activity_label;
use creso_agents::AgentRunState;
use creso_kit::assets::IconName as LucideIcon;
use creso_kit::component::button::{Button, ButtonVariants};
use creso_kit::component::{ActiveTheme, Icon, Sizable, tooltip::Tooltip};
use creso_kit::{
    App, InteractiveElement, IntoElement, MouseButton, MouseDownEvent, ParentElement,
    StatefulInteractiveElement, Styled, div, prelude::FluentBuilder as _, px, rems,
};

use super::provider_icon::provider_icon;
use super::tab_strip::tab_box::TabBox;
use super::{AgentPanelView, ChatCopy};

impl AgentPanelView {
    pub(super) fn render_agent_session_tab(
        &self,
        session: &ChatCopy,
        full_width: bool,
        selected: bool,
        rem: creso_kit::Pixels,
        cx: &App,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let chat_key = session.chat_key;
        // In the agent view, no chat is highlighted while another area is shown.
        let is_active = self.state.active_chat_id.as_deref() == Some(session.chat_id.as_str())
            && (!self.is_fullscreen() || self.stage_views.stage == super::stage::AiStage::Chat);
        let dot_color = session_status_color(session, cx);
        let tab_id = if full_width {
            "full-rail-session"
        } else {
            "dock-session-tab"
        };
        let tooltip = session_tab_tooltip(
            session.provider.display_name(),
            &session.title,
            activity_label(session.activity(SystemTime::now())),
            self.state.config.tooltip_title_chars,
        );
        let (bg, border) =
            super::fullscreen_rail::row_colors(is_active, selected, session.marked, theme);
        // Tabs have a fixed width without room for it.
        let is_read_aloud =
            full_width && (self.state.chats_read_aloud()).any(|chat_id| chat_id == session.chat_id);
        // Same outer width in both states, so switching chats never re-wraps the strip.
        let tab_box = TabBox::new(is_active, f32::from(rem));

        div()
            .id((tab_id, chat_key.number()))
            .relative()
            .flex()
            .items_center()
            .gap_1p5()
            .when(full_width, |tab| tab.min_w_0().max_w_full().w_full())
            .when(!full_width, Styled::flex_shrink_0)
            .py_0p5()
            .rounded_sm()
            .border_1()
            .border_l(px(tab_box.border_left))
            .border_r(px(tab_box.border_right))
            .pl(px(tab_box.padding_left))
            .pr(px(tab_box.padding_right))
            .border_color(border)
            .bg(bg)
            // Slightly under text_xs (0.75rem); still scales with UI zoom.
            .text_size(rems(0.6875))
            .cursor_pointer()
            .on_click(self.workspace_listener(move |this, event, window, cx| {
                this.click_agent_session_row(chat_key, full_width, event, window, cx);
            }))
            .on_mouse_down(
                MouseButton::Right,
                self.workspace_listener(move |this, event: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    this.open_agent_session_context_menu(chat_key, event.position, window, cx);
                }),
            )
            .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
            .when(session.marked, |tab| tab.child(super::fullscreen_rail::mark_line(theme.warning)))
            .when(is_read_aloud, |row| {
                row.child(
                    div()
                        .debug_selector(|| format!("ai-full-rail-speaker-{}", session.chat_id))
                        .flex_shrink_0()
                        .child(
                            Icon::new(LucideIcon::Volume2)
                                .xsmall()
                                .text_color(theme.primary),
                        ),
                )
            })
            .child(provider_icon(session.provider))
            .child(
                div()
                    .min_w_0()
                    .when(full_width, Styled::flex_1)
                    .when(!full_width, |title| {
                        title.w(rems(6.0)).flex_shrink_0().overflow_hidden()
                    })
                    .truncate()
                    .font_weight(if is_active {
                        creso_kit::FontWeight::BOLD
                    } else {
                        creso_kit::FontWeight::NORMAL
                    })
                    .text_color(theme.foreground)
                    .child(session.title.clone()),
            )
            .child(
                div()
                    .size(rems(0.375))
                    .flex_shrink_0()
                    .rounded_full()
                    .bg(dot_color),
            )
            .child(
                Button::new(("agent-session-archive", chat_key.number()))
                    .xsmall()
                    .ghost()
                    .flex_shrink_0()
                    .icon(Icon::new(LucideIcon::Inbox).xsmall())
                    .tooltip(tr!("agents.dock.archive_chat"))
                    .on_click(self.workspace_listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.archive_agent_session_row(chat_key, full_width, cx);
                    })),
            )
    }
}

/// What a chat does, as the dot beside its title tells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChatStatus {
    Is(AgentRunState),
    /// The agent is idle, but something it started still runs.
    Background,
    /// The chat goes on once a usage limit is lifted.
    WaitsForLimit,
}

impl ChatStatus {
    pub fn of(session: &ChatCopy) -> Self {
        if session.usage_limit_continue.is_some() {
            Self::WaitsForLimit
        } else if session.has_background_work(SystemTime::now()) {
            Self::Background
        } else {
            Self::Is(session.run_state)
        }
    }

    pub fn color(self, cx: &App) -> creso_kit::Hsla {
        match self {
            Self::Is(state) => run_state_color(state, cx),
            Self::Background => super::conversation::background_accent(cx),
            Self::WaitsForLimit => cx.theme().warning,
        }
    }
}

pub(crate) fn session_status_color(session: &ChatCopy, cx: &App) -> creso_kit::Hsla {
    ChatStatus::of(session).color(cx)
}

pub(crate) fn run_state_color(state: AgentRunState, cx: &App) -> creso_kit::Hsla {
    let theme = cx.theme();
    match state {
        AgentRunState::Idle => theme.muted_foreground,
        AgentRunState::Connecting | AgentRunState::Working => theme.primary,
        AgentRunState::WaitingForApproval => theme.warning,
        AgentRunState::Error => theme.danger,
    }
}

/// Tooltip for a chat tab: the title and the activity (which can be a running tool's
/// multi-line command) flattened to one line and capped at `max_title_chars` (a setting),
/// so long first prompts and shell scripts do not fill the screen.
fn session_tab_tooltip(
    provider: &str,
    title: &str,
    activity: &str,
    max_title_chars: usize,
) -> String {
    let title = one_line_capped(title, max_title_chars);
    let activity = one_line_capped(activity, max_title_chars);
    tr!(
        "agents.dock.right_click_to_rename",
        provider,
        title,
        activity
    )
}

/// `text` on one line, at most `max_chars` long. Truncating a label only cuts its width: the line
/// breaks of a shell script would still make it as tall as the script.
pub(super) fn one_line_capped(text: &str, max_chars: usize) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    creso_ui_shared::text::truncate_summary(&flat, max_chars)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tooltip_flattens_and_caps_long_titles() {
        let long = format!("Fix the\n  parser {}", "x".repeat(200));
        let tooltip = session_tab_tooltip("Claude", &long, "idle", 64);
        let title = tooltip
            .strip_prefix("Claude · ")
            .and_then(|rest| rest.strip_suffix(" · idle · Right-click to rename"))
            .unwrap_or_default();
        assert_eq!(title.chars().count(), 64);
        assert!(title.starts_with("Fix the parser x"));
        assert!(title.ends_with('…'));
    }

    #[test]
    fn tooltip_flattens_and_caps_long_tool_activity() {
        let command = format!(
            "`# Cap incremental\nrm -rf target/debug/incremental\n{}`",
            "y".repeat(200)
        );
        let tooltip = session_tab_tooltip("Cursor", "Free Up Space", &command, 64);
        let activity = tooltip
            .strip_prefix("Cursor · Free Up Space · ")
            .and_then(|rest| rest.strip_suffix(" · Right-click to rename"))
            .unwrap_or_default();
        assert!(!activity.contains('\n'));
        assert_eq!(activity.chars().count(), 64);
        assert!(activity.starts_with("`# Cap incremental rm -rf"));
        assert!(activity.ends_with('…'));
    }

    #[test]
    fn tooltip_keeps_short_titles_intact() {
        assert_eq!(
            session_tab_tooltip("Codex", "Short title", "2m ago", 64),
            "Codex · Short title · 2m ago · Right-click to rename"
        );
    }
}
