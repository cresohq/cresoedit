//! Mirrored AI Agent Dock — always mounted opposite CresoEdit's primary sidebar.
//!
//! Uses crisp Lucide vector icons (`Inbox` for Archive), clean hairline separators, and supports
//! dragging files/tabs directly onto the dock to attach them as prompt context.

use crate::agent_panel::provider_icon::{
    new_chat_button_content, new_chat_button_size_rems, provider_icon,
};
use crate::agent_panel::settings_view::DETECTING_LABEL;
use crate::agent_panel::{AgentPanelView, surface::AgentPanelEvent};
use creso_agents::{AgentRunState, CliStatus, ProviderId};
use creso_core::SidebarPosition;
use gpui_kit::assets::IconName as LucideIcon;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{ActiveTheme, Icon, Sizable, tooltip::Tooltip};
use gpui_kit::{
    App, Context, Div, ExternalPaths, InteractiveElement, IntoElement, MouseButton, MouseDownEvent,
    ParentElement, StatefulInteractiveElement, Styled, div, prelude::FluentBuilder as _, px, rems,
};

use crate::agent_panel::AgentSessionState;
use crate::agent_panel::tab_strip::ChatTabStripView;
use crate::agent_panel::tab_strip::tab_box::TabBox;
use crate::agent_registry::SharedCliState;
use crate::split_view::{DraggedEditorTab, DraggedSidebarFiles};
use crate::window_chrome::panel_strip;

impl AgentPanelView {
    /// Renders the collapsible AI Agent Dock opposite the primary sidebar, leaving
    /// room for what the window has in its corner.
    pub(crate) fn render_agent_dock(
        &self,
        is_fullscreen: bool,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let dock_side = self.state.config.dock_side;

        let strip = panel_strip(
            "agent-dock-window-drag-strip",
            dock_side,
            is_fullscreen,
            &self.window_frame,
            cx,
        );

        let mut container = div()
            .id("agent-dock-panel")
            .occlude()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .w_full()
            .h_full()
            .overflow_hidden()
            .bg(theme.sidebar)
            .border_color(theme.border)
            .px_2p5()
            .pb_2p5()
            .pt(if strip.is_some() { px(0.0) } else { px(8.0) })
            .gap_2()
            .on_drop::<DraggedSidebarFiles>(self.workspace_listener(
                |this, drag: &DraggedSidebarFiles, window, cx| {
                    this.attach_dropped_paths_to_agent(drag.paths.to_vec(), window, cx);
                },
            ))
            .on_drop::<DraggedEditorTab>(self.workspace_listener(
                |this, drag: &DraggedEditorTab, window, cx| {
                    this.attach_dropped_tab_to_agent(drag.doc_id, window, cx);
                },
            ))
            .on_drop::<ExternalPaths>(self.workspace_listener(
                |this, paths: &ExternalPaths, window, cx| {
                    this.attach_dropped_paths_to_agent(paths.paths().to_vec(), window, cx);
                },
            ));

        container = match dock_side {
            SidebarPosition::Left => container.border_r_1(),
            SidebarPosition::Right => container.border_l_1(),
        };

        container = container.children(strip).child(self.render_dock_header(cx));
        let visible_sessions = self.visible_agent_sessions(cx);
        if !visible_sessions.is_empty() {
            container = container.child(self.render_dock_session_tabs(cx));
        }

        if self.state.show_archive_drawer {
            return container.child(self.render_archive_drawer(cx));
        }
        if let Some(preview) = &self.archive_preview {
            return container.child(self.render_archive_preview(preview, cx));
        }

        if self.shows_cli_onboarding(cx) && visible_sessions.is_empty() {
            return container.child(self.render_agent_onboarding_card(cx));
        }

        if let Some(active_id) = self.active_agent_session_id(cx)
            && let Some(session) = self.agent_session_ref(active_id, cx)
        {
            container.child(self.render_agent_conversation(session, cx))
        } else {
            container.child(self.render_dock_launcher(cx))
        }
    }

    /// Title and new-chat buttons on the left, actions on the right. In a narrow dock the
    /// actions wrap onto their own line (still right-aligned) instead of covering the providers.
    fn render_dock_header(&self, cx: &Context<'_, Self>) -> Div {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let fg = theme.foreground;

        div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_1()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap_1p5()
                    .min_w_0()
                    .child(
                        Icon::new(LucideIcon::Bot)
                            .xsmall()
                            .text_color(theme.primary),
                    )
                    .child(
                        div()
                            .text_xs()
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .text_color(fg)
                            .child(tr!("agents.dock.agents")),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .child(format!("{}", self.visible_agent_sessions(cx).len())),
                    )
                    .child(self.render_new_agent_buttons(cx)),
            )
            .child(self.render_dock_header_actions(cx))
    }

    fn render_new_agent_buttons(&self, cx: &Context<'_, Self>) -> Div {
        let theme = cx.theme();
        let mut row = div().flex().flex_row().flex_wrap().items_center().gap_0p5();
        let (width, height) = new_chat_button_size_rems();

        for provider in self.state.profiles.enabled_providers() {
            let installed = Self::is_cli_installed(provider, cx);
            let fg = theme.foreground;
            let muted = theme.muted_foreground;
            row = row.child(
                Button::new(("dock-new-agent", provider as usize))
                    .xsmall()
                    .ghost()
                    .text_color(if installed { fg } else { muted })
                    .w(rems(width))
                    .h(rems(height))
                    .child(new_chat_button_content(provider))
                    .tooltip(tr!(
                        "agents.dock.new_chat",
                        provider = provider.display_name()
                    ))
                    .on_click(self.workspace_listener(move |this, _, window, cx| {
                        this.spawn_agent_session(provider, window, cx);
                    })),
            );
        }

        row
    }

    fn render_dock_header_actions(&self, cx: &Context<'_, Self>) -> Div {
        let archived_count = self.visible_archived_chats(cx).len();
        let archive_tooltip = if archived_count > 0 {
            tr!("agents.dock.archive_2", archived_count)
        } else {
            String::from(tr!("agents.dock.archive"))
        };

        div()
            .flex()
            .flex_row()
            .flex_shrink_0()
            .ml_auto()
            .items_center()
            .gap_0p5()
            .child(
                Button::new("agent-dock-pilot-btn")
                    .xsmall()
                    .ghost()
                    .icon(Icon::new(LucideIcon::Play).xsmall())
                    .tooltip(tr!("agents.dock.open_creso_pilot"))
                    .on_click(self.workspace_listener(|this, _, window, cx| {
                        crate::workspace::pull_requests::open_pilot_view(this, window, cx);
                    })),
            )
            .child(
                Button::new("agent-dock-archive-btn")
                    .xsmall()
                    .ghost()
                    .icon(Icon::new(LucideIcon::Inbox).xsmall())
                    .tooltip(archive_tooltip)
                    .on_click(self.workspace_listener(|this, _, window, cx| {
                        let show_archive_drawer = !this.agent_state(cx).show_archive_drawer;
                        this.update_agent_state(cx, |agents| {
                            agents.show_archive_drawer = show_archive_drawer;
                        });
                        if this.agent_state(cx).show_archive_drawer {
                            this.sync_workspace_chat_store(window, cx);
                        } else {
                            this.focus_agent_prompt_if_visible(window, cx);
                        }
                        cx.notify();
                    })),
            )
            .child(
                Button::new("agent-dock-fullscreen-btn")
                    .xsmall()
                    .ghost()
                    .icon(Icon::new(LucideIcon::Maximize).xsmall())
                    .tooltip(crate::actions::shortcut_text(tr_template!(
                        "agents.dock.open_fullscreen_ai_workspace"
                    )))
                    .on_click(cx.listener(|_, _, _, cx| {
                        cx.emit(AgentPanelEvent::ToggleFullscreen);
                    })),
            )
            .child(
                Button::new("agent-dock-settings-btn")
                    .xsmall()
                    .ghost()
                    .icon(Icon::new(LucideIcon::Settings2).xsmall())
                    .tooltip(tr!("agents.dock.clis_updates_accounts"))
                    .on_click(self.workspace_listener(|this, _, window, cx| {
                        this.open_provider_settings(window, cx);
                    })),
            )
            .child(
                Button::new("agent-dock-close-btn")
                    .xsmall()
                    .ghost()
                    .label("×")
                    .tooltip(crate::actions::shortcut_text(tr_template!(
                        "agents.dock.hide_agent_dock"
                    )))
                    .on_click(self.workspace_listener(|this, _, window, cx| {
                        this.toggle_agent_dock(window, cx);
                    })),
            )
    }

    /// The chat tab strip under the header. Compact view is a fixed-height row, cached so a
    /// sideways scroll renders only the strip; Expanded grows with its rows.
    fn render_dock_session_tabs(&self, cx: &Context<'_, Self>) -> Div {
        let strip = self.tab_strip.clone();
        let container = div()
            .flex_shrink_0()
            .pb_1p5()
            .border_b_1()
            .border_color(cx.theme().border);
        if self.state.config.chat_tabs.is_compact() {
            container.child(strip.cached(ChatTabStripView::compact_slot_style()))
        } else {
            container.child(strip)
        }
    }

    pub(super) fn render_agent_session_tab(
        &self,
        session: &AgentSessionState,
        full_width: bool,
        selected: bool,
        rem: gpui_kit::Pixels,
        cx: &App,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let local_id = session.local_id;
        // In the fullscreen rail, no chat is highlighted while the PR or Pilot view is shown.
        let is_active = self.state.active_chat_id.as_deref() == Some(session.chat_id.as_str())
            && (!full_width || self.stage_views.stage == super::stage::AiStage::Chat);
        let dot_color = session_status_color(session, cx);
        let tab_id = if full_width {
            "full-rail-session"
        } else {
            "dock-session-tab"
        };
        let tooltip = session_tab_tooltip(
            session.provider.display_name(),
            &session.title,
            session.activity_label(),
            self.state.config.tooltip_title_chars,
        );
        let (bg, border) =
            super::fullscreen_rail::row_colors(is_active, selected, session.marked, theme);
        // Same outer width in both states, so switching chats never re-wraps the strip.
        let tab_box = TabBox::new(is_active, f32::from(rem));

        div()
            .id((tab_id, local_id))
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
                this.click_agent_session_row(local_id, full_width, event, window, cx);
            }))
            .on_mouse_down(
                MouseButton::Right,
                self.workspace_listener(move |this, event: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    this.open_agent_session_context_menu(local_id, event.position, window, cx);
                }),
            )
            .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
            .when(session.marked, |tab| tab.child(super::fullscreen_rail::mark_line(theme.warning)))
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
                        gpui_kit::FontWeight::BOLD
                    } else {
                        gpui_kit::FontWeight::NORMAL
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
                Button::new(("agent-session-archive", local_id))
                    .xsmall()
                    .ghost()
                    .flex_shrink_0()
                    .icon(Icon::new(LucideIcon::Inbox).xsmall())
                    .tooltip(tr!("agents.dock.archive_chat"))
                    .on_click(self.workspace_listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.archive_agent_session_row(local_id, full_width, cx);
                    })),
            )
    }

    fn render_dock_launcher(&self, cx: &Context<'_, Self>) -> Div {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let fg = theme.foreground;
        let hover_bg = theme.secondary_hover;

        let mut list = div().flex().flex_col().flex_1().gap_1p5().py_2().child(
            div()
                .text_xs()
                .text_color(muted)
                .child(tr!("agents.dock.start_an_agent_in_this_workspace")),
        );

        for provider in self.state.profiles.enabled_providers() {
            let cli = cx.try_global::<SharedCliState>();
            let status = cli.and_then(|cli| cli.cli_statuses.get(&provider));
            let installed = status.is_some_and(CliStatus::is_installed);
            let pending = cli.is_none_or(|cli| cli.is_pending(provider));
            let version_text = status
                .and_then(|s| s.version.as_deref())
                .unwrap_or_else(|| {
                    if installed {
                        tr!("agents.dock.installed")
                    } else if pending {
                        DETECTING_LABEL.text()
                    } else {
                        tr!("agents.shared.not_installed")
                    }
                });

            list = list.child(
                div()
                    .id(("dock-launch-card", provider as usize))
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .px_2p5()
                    .py_2()
                    .rounded_md()
                    .bg(theme.secondary.opacity(0.6))
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover_bg))
                    .on_click(self.workspace_listener(move |this, _, window, cx| {
                        if installed {
                            this.spawn_agent_session(provider, window, cx);
                        } else {
                            this.install_agent_cli(provider, window, cx);
                        }
                    }))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_0p5()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .text_color(fg)
                                    .child(provider.display_name()),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(muted)
                                    .child(version_text.to_owned()),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.primary)
                            .child(if installed {
                                tr!("agents.dock.start")
                            } else {
                                tr!("common.install")
                            }),
                    ),
            );
        }

        list
    }

    pub(crate) fn render_agent_onboarding_card(&self, cx: &Context<'_, Self>) -> impl IntoElement {
        let theme = cx.theme();
        let fg = theme.foreground;
        let muted = theme.muted_foreground;

        if self.state.profiles.enabled_providers().next().is_none() {
            return div()
                .id("agent-onboarding-disabled")
                .py_3()
                .text_xs()
                .text_color(muted)
                .child(tr!("agents.dock.enable_a_provider_in_settings"));
        }

        let mut card = div()
            .id("agent-onboarding-scroll")
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.0))
            .overflow_y_scroll()
            .gap_2()
            .py_1()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .text_color(fg)
                            .child(tr!("agents.dock.set_up_your_ai_clis")),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .child(tr!("agents.dock.install_coding_agents_directly_from")),
                    ),
            );

        for provider in self.state.profiles.enabled_providers() {
            card = card.child(self.render_onboarding_provider_row(provider, cx));
        }

        card.child(
            Button::new("onboard-open-settings-btn")
                .xsmall()
                .ghost()
                .label(tr!("agents.dock.open_settings_providers"))
                .on_click(self.workspace_listener(|this, _, window, cx| {
                    this.open_provider_settings(window, cx);
                })),
        )
    }

    fn render_onboarding_provider_row(&self, provider: ProviderId, cx: &Context<'_, Self>) -> Div {
        let theme = cx.theme();
        let fg = theme.foreground;
        let muted = theme.muted_foreground;
        let task = cx
            .try_global::<SharedCliState>()
            .and_then(|cli| cli.cli_tasks.get(&provider));
        let running = task.is_some_and(|t| t.running);
        let status_line = task.map_or_else(
            || provider.protocol_label().to_owned(),
            |t| {
                if t.running {
                    t.action_label.clone()
                } else if let Some((_, msg)) = &t.last_result {
                    msg.clone()
                } else {
                    provider.protocol_label().to_owned()
                }
            },
        );

        let mut row = div()
            .flex()
            .flex_col()
            .gap_1()
            .p_2p5()
            .rounded_md()
            .bg(theme.secondary.opacity(0.6))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .text_color(fg)
                                    .child(provider.display_name()),
                            )
                            .child(div().text_xs().text_color(muted).child(status_line)),
                    )
                    .child(
                        Button::new(("onboard-install-btn", provider as usize))
                            .xsmall()
                            .label(if running {
                                tr!("agents.shared.installing")
                            } else {
                                tr!("common.install")
                            })
                            .on_click(self.workspace_listener(move |this, _, window, cx| {
                                this.install_agent_cli(provider, window, cx);
                            })),
                    ),
            )
            .child(div().text_xs().text_color(muted).child(
                match creso_agents::install_preview(provider) {
                    Ok(preview) => preview.command,
                    Err(unavailable) => unavailable,
                },
            ));

        if let Some(t) = task
            && !t.logs.is_empty()
        {
            let tail: String = t
                .logs
                .iter()
                .rev()
                .take(4)
                .cloned()
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect::<Vec<_>>()
                .join("\n");
            row = row.child(
                div()
                    .p_1p5()
                    .rounded_sm()
                    .bg(theme.background)
                    .text_xs()
                    .text_color(muted)
                    .child(tail),
            );
        }

        row
    }
}

/// Status dot color of a chat: like [`run_state_color`], but an idle chat whose agent still
/// works in the background gets the background accent instead of the muted Ready color.
pub(crate) fn session_status_color(session: &AgentSessionState, cx: &App) -> gpui_kit::Hsla {
    if session.usage_limit_continue.is_some() {
        cx.theme().warning
    } else if session.has_background_work() {
        super::conversation::background_accent(cx)
    } else {
        run_state_color(session.run_state, cx)
    }
}

pub(crate) fn run_state_color(state: AgentRunState, cx: &App) -> gpui_kit::Hsla {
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

fn one_line_capped(text: &str, max_chars: usize) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    crate::git_blame::truncate_summary(&flat, max_chars)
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
