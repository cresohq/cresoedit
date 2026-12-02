//! Mirrored AI Agent Dock — always mounted opposite CresoEdit's primary sidebar.
//!
//! Uses crisp Lucide vector icons (`Inbox` for Archive), clean hairline separators, and supports
//! dragging files/tabs directly onto the dock to attach them as prompt context.

use crate::agent_panel::{AgentPanelView, surface::AgentPanelEvent};
use creso_agents::{AgentRunState, CliStatus, ProviderId};
use creso_core::SidebarPosition;
use gpui_kit::assets::IconName as LucideIcon;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{ActiveTheme, Icon, Sizable, tooltip::Tooltip};
use gpui_kit::{
    Context, Div, ExternalPaths, InteractiveElement, IntoElement, MouseButton, MouseDownEvent,
    ParentElement, StatefulInteractiveElement, Styled, div, img, prelude::FluentBuilder as _, px,
    rems,
};

use crate::agent_panel::AgentSessionState;
use crate::agent_registry::SharedCliState;
use crate::split_view::{DraggedEditorTab, DraggedSidebarFiles};
use crate::window_chrome::left_panel_drag_strip;

/// Drag token for horizontally resizing the mirrored AI Agent Dock.
#[derive(Debug, Clone, Copy)]
pub(crate) struct AgentDockResizeDrag;

impl AgentPanelView {
    /// Renders the collapsible AI Agent Dock opposite the primary sidebar, respecting macOS
    /// traffic lights when the dock is on the left edge.
    pub(crate) fn render_agent_dock(
        &self,
        is_fullscreen: bool,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let dock_side = self.config(cx).agent_dock_position();
        let scaled_width = px(self.config(cx).agent_dock_width * self.config(cx).ui_scale);

        let reserve_left_drag_strip = !is_fullscreen && dock_side == SidebarPosition::Left;

        let mut container = div()
            .id("agent-dock-panel")
            .occlude()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .w(scaled_width)
            .h_full()
            .overflow_hidden()
            .bg(theme.sidebar)
            .border_color(theme.border)
            .px_2p5()
            .pb_2p5()
            .pt(if reserve_left_drag_strip {
                px(0.0)
            } else {
                px(8.0)
            })
            .gap_2()
            .on_drop::<DraggedSidebarFiles>(self.workspace_listener(
                |this, drag: &DraggedSidebarFiles, window, cx| {
                    this.attach_dropped_paths_to_agent(drag.paths.clone(), window, cx);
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

        if reserve_left_drag_strip {
            container = container.child(left_panel_drag_strip("agent-dock-window-drag-strip"));
        }

        container = container.child(self.render_dock_header(cx));
        let visible_sessions = self.visible_agent_sessions(cx);
        if !visible_sessions.is_empty() {
            container = container.child(self.render_dock_session_tabs(cx));
        }

        if self.state.show_archive_drawer {
            return container.child(self.render_workspace_archive_list("dock", cx));
        }

        if !self.any_enabled_cli_installed(cx) && visible_sessions.is_empty() {
            return container.child(self.render_agent_onboarding_card(cx));
        }

        if let Some(active_id) = self.active_agent_session_id(cx)
            && let Some(session) = self.agent_session_ref(active_id, cx)
        {
            container.child(self.render_agent_conversation(session, true, cx))
        } else {
            container.child(self.render_dock_launcher(cx))
        }
    }

    fn render_dock_header(&self, cx: &Context<'_, Self>) -> Div {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let fg = theme.foreground;

        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap_1()
            .child(
                div()
                    .flex()
                    .flex_row()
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
                            .child("Agents"),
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
        let mut row = div().flex().flex_row().items_center().gap_0p5();

        for provider in self.state.profiles.enabled_providers() {
            let installed = Self::is_cli_installed(provider, cx);
            let fg = theme.foreground;
            let muted = theme.muted_foreground;
            row = row.child(
                Button::new(("dock-new-agent", provider as usize))
                    .xsmall()
                    .ghost()
                    .text_color(if installed { fg } else { muted })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_0p5()
                            .child("+")
                            .child(provider_icon(provider)),
                    )
                    .tooltip(format!("New {} chat", provider.display_name()))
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
            format!("Archive ({archived_count})")
        } else {
            String::from("Archive")
        };

        div()
            .flex()
            .flex_row()
            .items_center()
            .gap_0p5()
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
                    .tooltip("Open Fullscreen AI Workspace (⌘I)")
                    .on_click(cx.listener(|_, _, _, cx| {
                        cx.emit(AgentPanelEvent::ToggleFullscreen);
                    })),
            )
            .child(
                Button::new("agent-dock-settings-btn")
                    .xsmall()
                    .ghost()
                    .icon(Icon::new(LucideIcon::Settings2).xsmall())
                    .tooltip("CLIs, Updates & Accounts")
                    .on_click(self.workspace_listener(|this, _, window, cx| {
                        this.open_agent_settings(window, cx);
                    })),
            )
            .child(
                Button::new("agent-dock-close-btn")
                    .xsmall()
                    .ghost()
                    .label("×")
                    .tooltip("Hide Agent Dock (⌘L)")
                    .on_click(self.workspace_listener(|this, _, window, cx| {
                        this.toggle_agent_dock(window, cx);
                    })),
            )
    }

    fn render_dock_session_tabs(&self, cx: &Context<'_, Self>) -> Div {
        let theme = cx.theme();
        let mut strip = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap_1()
            .pb_1p5()
            .border_b_1()
            .border_color(theme.border);

        for session in self.visible_agent_sessions(cx) {
            strip = strip.child(self.render_agent_session_tab(session, false, cx));
        }

        strip
    }

    pub(super) fn render_agent_session_tab(
        &self,
        session: &AgentSessionState,
        full_width: bool,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let local_id = session.local_id;
        let is_active = self.state.active_chat_id.as_deref() == Some(session.chat_id.as_str());
        let dot_color = run_state_color(session.run_state, cx);
        let tab_id = if full_width {
            "full-rail-session"
        } else {
            "dock-session-tab"
        };
        let provider = session.provider.display_name();
        let tooltip = format!(
            "{provider} · {} · {} · Right-click to rename",
            session.title,
            session.activity_label()
        );
        let bg = if is_active {
            theme.primary.opacity(0.28)
        } else {
            theme.transparent
        };

        div()
            .id((tab_id, local_id))
            .flex()
            .items_center()
            .gap_1p5()
            .when(full_width, |tab| tab.min_w_0().max_w_full().w_full())
            .when(!full_width, Styled::flex_shrink_0)
            .pl_1p5()
            .pr_0p5()
            .py_0p5()
            .rounded_sm()
            .border_1()
            .when(is_active, Styled::border_l_4)
            .when(!is_active, Styled::pl_2p5)
            .border_color(if is_active {
                theme.primary
            } else {
                theme.transparent
            })
            .bg(bg)
            // Slightly under text_xs (0.75rem); still scales with UI zoom.
            .text_size(rems(0.6875))
            .cursor_pointer()
            .on_click(self.workspace_listener(move |this, _, window, cx| {
                this.select_agent_session(local_id, window, cx);
            }))
            .on_mouse_down(
                MouseButton::Right,
                self.workspace_listener(move |this, event: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    this.open_agent_session_context_menu(local_id, event.position, window, cx);
                }),
            )
            .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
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
                    .tooltip("Archive chat")
                    .on_click(self.workspace_listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.archive_agent_session(local_id, cx);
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
                .child("Start an agent in this workspace:"),
        );

        for provider in self.state.profiles.enabled_providers() {
            let status = cx
                .try_global::<SharedCliState>()
                .and_then(|cli| cli.cli_statuses.get(&provider));
            let installed = status.is_some_and(CliStatus::is_installed);
            let version_text = status
                .and_then(|s| s.version.as_deref())
                .unwrap_or(if installed {
                    "Installed"
                } else {
                    "Not installed"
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
                            this.install_agent_cli(provider, cx);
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
                            .child(if installed { "Start →" } else { "Install" }),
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
                .child("Enable a provider in Settings → Agents to start a chat.");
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
                            .child("Set up your AI CLIs"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .child("Install coding agents directly from CresoEdit."),
                    ),
            );

        for provider in self.state.profiles.enabled_providers() {
            card = card.child(self.render_onboarding_provider_row(provider, cx));
        }

        card.child(
            Button::new("onboard-open-settings-btn")
                .xsmall()
                .ghost()
                .label("Open Settings → Agents")
                .on_click(self.workspace_listener(|this, _, window, cx| {
                    this.open_agent_settings(window, cx);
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
                            .label(if running { "Installing…" } else { "Install" })
                            .on_click(self.workspace_listener(move |this, _, _, cx| {
                                this.install_agent_cli(provider, cx);
                            })),
                    ),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(muted)
                    .child(provider.install_shell_command()),
            );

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

    /// Renders this workspace's local Chat Archive (click to restore & resume; `×` to delete permanently).
    pub(crate) fn render_workspace_archive_list(
        &self,
        scope: &'static str,
        cx: &Context<'_, Self>,
    ) -> Div {
        let theme = cx.theme();
        let fg = theme.foreground;
        let muted = theme.muted_foreground;
        let hover_bg = theme.secondary_hover;

        let mut list = div()
            .id((scope, 1000_usize))
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.0))
            .overflow_y_scroll()
            .gap_1();

        let filtered: Vec<_> = self
            .visible_archived_chats(cx)
            .into_iter()
            .filter(|item| {
                self.state
                    .archive_filter
                    .is_none_or(|provider| item.provider == provider)
            })
            .collect();

        if filtered.is_empty() {
            list = list.child(
                div()
                    .py_3()
                    .text_xs()
                    .text_color(muted)
                    .child("No archived chats in this workspace yet."),
            );
        } else {
            for (idx, item) in filtered.into_iter().enumerate() {
                let chat_id_restore = item.id.clone();
                let chat_id_delete = item.id.clone();
                let subtitle = format!(
                    "{} · {} msg",
                    item.provider.display_name(),
                    item.messages.len(),
                );
                list = list.child(
                    div()
                        .id((scope, 2000_usize + idx))
                        .flex()
                        .flex_col()
                        .gap_0p5()
                        .px_2()
                        .py_1p5()
                        .rounded_sm()
                        .bg(theme.secondary.opacity(0.5))
                        .cursor_pointer()
                        .hover(move |s| s.bg(hover_bg))
                        .on_click(self.workspace_listener(move |this, _, window, cx| {
                            this.restore_archived_chat(&chat_id_restore, window, cx);
                        }))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .gap_1()
                                .child(
                                    div()
                                        .text_xs()
                                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                        .text_color(fg)
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .child(item.title.clone()),
                                )
                                .child(
                                    Button::new((scope, 3000_usize + idx))
                                        .xsmall()
                                        .ghost()
                                        .label("×")
                                        .tooltip("Delete permanently")
                                        .on_click(self.workspace_listener(
                                            move |this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.delete_archived_chat(&chat_id_delete, cx);
                                            },
                                        )),
                                ),
                        )
                        .child(div().text_xs().text_color(muted).child(subtitle)),
                );
            }
        }

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.0))
            .gap_2()
            .child(self.render_archive_filter_bar(scope, cx))
            .child(list)
    }

    fn render_archive_filter_bar(&self, scope: &'static str, cx: &Context<'_, Self>) -> Div {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let all_active = self.state.archive_filter.is_none();

        let mut filter_pills = div().flex().flex_row().flex_wrap().gap_1().child(
            div()
                .id((scope, 900_usize))
                .px_1p5()
                .py_0p5()
                .rounded_sm()
                .text_xs()
                .cursor_pointer()
                .bg(if all_active {
                    theme.primary
                } else {
                    theme.secondary.opacity(0.6)
                })
                .text_color(if all_active {
                    theme.primary_foreground
                } else {
                    muted
                })
                .on_click(self.workspace_listener(|this, _, _, cx| {
                    this.update_agent_state(cx, |agents| agents.archive_filter = None);
                    cx.notify();
                }))
                .child("All"),
        );

        for provider in self.state.profiles.enabled_providers() {
            let active = self.state.archive_filter == Some(provider);
            filter_pills = filter_pills.child(
                Button::new((scope, 901_usize + provider as usize))
                    .small()
                    .ghost()
                    .bg(if active {
                        theme.primary.opacity(0.2)
                    } else {
                        theme.secondary.opacity(0.6)
                    })
                    .child(provider_icon(provider))
                    .tooltip(provider.display_name())
                    .on_click(self.workspace_listener(move |this, _, _, cx| {
                        this.update_agent_state(cx, |agents| {
                            agents.archive_filter = Some(provider);
                        });
                        cx.notify();
                    })),
            );
        }

        filter_pills
    }
}

pub(crate) fn provider_icon(provider: ProviderId) -> Div {
    let path = format!("agents/{}.png", provider.as_str());
    div()
        .size(rems(1.5))
        .flex_shrink_0()
        .child(img(path).size_full())
}

pub(crate) fn run_state_color(
    state: AgentRunState,
    cx: &Context<'_, AgentPanelView>,
) -> gpui_kit::Hsla {
    let theme = cx.theme();
    match state {
        AgentRunState::Idle => theme.muted_foreground,
        AgentRunState::Connecting | AgentRunState::Working => theme.primary,
        AgentRunState::WaitingForApproval => theme.warning,
        AgentRunState::Error => theme.danger,
    }
}
