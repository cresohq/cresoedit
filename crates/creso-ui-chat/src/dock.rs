//! Mirrored AI Agent Dock — always mounted opposite CresoEdit's primary sidebar.
//!
//! Uses crisp Lucide vector icons (`Inbox` for Archive), clean hairline separators, and supports
//! dragging files/tabs directly onto the dock to attach them as prompt context.

use crate::AGENT_BAR_REMS;
use crate::dock_row::{ACTION_WIDTH_REMS, DockRow, DockRowContent, EDGE_REMS, GRAB_REMS};
use crate::provider_icon::{new_chat_button_content, new_chat_button_size_rems};
use crate::settings_view::DETECTING_LABEL;
use crate::{AgentPanelView, fullscreen_rail::overview_slot};
use creso_agents::{CliStatus, ProviderId};
use creso_core::SidebarPosition;
use creso_kit::assets::IconName as LucideIcon;
use creso_kit::component::button::{Button, ButtonVariants};
use creso_kit::component::{ActiveTheme, Icon, Sizable};
use creso_kit::{
    Context, Div, ExternalPaths, InteractiveElement, IntoElement, ParentElement, Pixels,
    StatefulInteractiveElement, Styled, div, prelude::FluentBuilder as _, px, rems,
};
use creso_ui_agents::chats;

use crate::tab_strip::ChatTabStripView;
use creso_ui_shared::drag::{DraggedEditorTab, DraggedSidebarFiles};
use creso_ui_shared::window_chrome::{
    corner_width, has_traffic_lights, left_corner, right_corner, window_drag_flex_fill,
};

/// Width in pixels of the line between the dock and the editor.
const DOCK_BORDER: f32 = 1.0;

impl AgentPanelView {
    /// Renders the collapsible AI Agent Dock opposite the primary sidebar.
    pub(crate) fn render_agent_dock(
        &self,
        window_fullscreen: bool,
        rem: Pixels,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let dock_side = self.state.config.dock_side;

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

        container = container.child(self.render_dock_header(window_fullscreen, rem, cx));
        if let Some(overview) = self.overview() {
            return container.child(overview.clone().cached(overview_slot()));
        }
        let visible_sessions = self.visible_agent_sessions(cx);
        if !visible_sessions.is_empty() {
            container = container.child(self.render_dock_session_tabs(cx));
        }
        container = container.children(self.render_project_notices(cx));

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

    /// The top row of the dock, up to its edges: what the window has in its corner, the new-chat
    /// buttons, space that moves the window, and the actions. Buttons that do not fit go below.
    fn render_dock_header(
        &self,
        window_fullscreen: bool,
        rem: Pixels,
        cx: &Context<'_, Self>,
    ) -> Div {
        let side = self.state.config.dock_side;
        // macOS hides the traffic lights of a fullscreen window.
        let held = !(has_traffic_lights() && window_fullscreen);
        let corner = match side {
            SidebarPosition::Left => left_corner(held, &self.window_frame, cx),
            SidebarPosition::Right => right_corner(held, &self.window_frame, cx),
        };
        let corner_width = if corner.is_some() {
            corner_width(side, self.window_frame.read(cx).state(), rem.into())
        } else {
            0.0
        };
        // All projects have no buttons of one project.
        let overview = self.overview().is_some();
        let fitting = DockRow::fitting(DockRowContent {
            width: self.dock_width.get() - DOCK_BORDER,
            rem: rem.into(),
            corner: corner_width,
            new_chats: if overview {
                0
            } else {
                self.state.chat_profiles(cx).enabled_providers().count()
            },
            actions: self.dock_action_count(),
        });
        let (left, right) = match side {
            SidebarPosition::Left => (corner, None),
            SidebarPosition::Right => (None, corner),
        };
        let row = div()
            .debug_selector(|| "agent-dock-row".into())
            .flex()
            .flex_row()
            .flex_shrink_0()
            .items_center()
            .h(rems(AGENT_BAR_REMS))
            // The traffic lights keep their size at any interface zoom.
            .when(has_traffic_lights(), |row| row.min_h(px(30.0)))
            .mx_neg_2p5()
            .when(left.is_none(), |row| row.pl(rems(EDGE_REMS)))
            .when(right.is_none(), |row| row.pr(rems(EDGE_REMS)))
            .children(left)
            .when(fitting == DockRow::Everything && !overview, |row| {
                row.child(
                    self.render_new_agent_buttons(cx)
                        .gap_0()
                        .flex_nowrap()
                        .flex_shrink_0(),
                )
            })
            .child(
                div()
                    .debug_selector(|| "agent-dock-grab".into())
                    .flex()
                    .flex_1()
                    .min_w(rems(GRAB_REMS))
                    .h_full()
                    .child(window_drag_flex_fill("agent-dock-window-drag-strip")),
            )
            .when(fitting != DockRow::Corner, |row| {
                row.child(self.render_dock_header_actions(cx))
            })
            .children(right);

        // The gap below the row is the one the sidebar of an agent window has there.
        let header = div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .child(row)
            .child(self.render_navigation_header(cx).mt_2());
        if overview && fitting != DockRow::Corner {
            return header;
        }
        match fitting {
            DockRow::Everything => header,
            DockRow::Actions => header.child(self.render_new_agent_buttons(cx).gap_0()),
            DockRow::Corner => header.child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .when(!overview, |row| {
                        row.child(self.render_new_agent_buttons(cx).gap_0())
                    })
                    .child(self.render_dock_header_actions(cx).ml_auto()),
            ),
        }
    }

    /// One small button per provider that starts a chat with it (dock and agent view).
    pub(super) fn render_new_agent_buttons(&self, cx: &Context<'_, Self>) -> Div {
        let theme = cx.theme();
        let mut row = div()
            .debug_selector(|| "new-chat-buttons".into())
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap_0p5();
        let (width, height) = new_chat_button_size_rems();

        for provider in self.state.chat_profiles(cx).enabled_providers() {
            let installed = self.is_cli_installed(provider, cx);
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

    /// The number of buttons [`Self::render_dock_header_actions`] draws.
    const fn dock_action_count(&self) -> usize {
        if self.overview().is_some() {
            1
        } else if self.state.config.areas.pilot {
            4
        } else {
            3
        }
    }

    fn render_dock_header_actions(&self, cx: &Context<'_, Self>) -> Div {
        if self.overview().is_some() {
            return div().flex_shrink_0().child(self.render_dock_close_button());
        }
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
            .items_center()
            .debug_selector(|| "agent-dock-actions".into())
            .when(self.state.config.areas.pilot, |actions| {
                actions.child(
                    Button::new("agent-dock-pilot-btn")
                        .xsmall()
                        .ghost()
                        .icon(Icon::new(LucideIcon::Play).xsmall())
                        .tooltip(tr!("agents.dock.open_creso_pilot"))
                        .on_click(self.workspace_listener(|this, _, window, cx| {
                            this.open_pilot_view(window, cx);
                        })),
                )
            })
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
                            this.sync_workspace_chat_store(cx);
                        } else {
                            this.focus_agent_prompt_if_visible(window, cx);
                        }
                        cx.notify();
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
            .child(self.render_dock_close_button())
    }

    fn render_dock_close_button(&self) -> Button {
        Button::new("agent-dock-close-btn")
            .xsmall()
            .ghost()
            .label("×")
            .w(rems(ACTION_WIDTH_REMS))
            .tooltip(creso_ui_shared::actions::shortcut_text(tr_template!(
                "agents.dock.hide_agent_dock"
            )))
            .on_click(self.workspace_listener(|this, _, window, cx| {
                this.toggle_chat_sidebar(window, cx);
            }))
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
            let cli = chats::clis(cx);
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
                                    .font_weight(creso_kit::FontWeight::SEMIBOLD)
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
                            .font_weight(creso_kit::FontWeight::SEMIBOLD)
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
        let task = chats::clis(cx).and_then(|cli| cli.cli_tasks.get(&provider));
        let running = task.is_some_and(|t| t.running);
        let status_line = task.map_or_else(
            || provider.protocol_label().to_owned(),
            |t| {
                if t.running {
                    t.action_label()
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
                                    .font_weight(creso_kit::FontWeight::SEMIBOLD)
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
