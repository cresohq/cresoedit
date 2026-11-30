//! Workspace render helpers, status bar, welcome screen, and action attachment.

use std::fmt::Write as _;

use creso_core::{DocumentId, ImageToolbarPosition, LineEnding, SidebarPosition};
use gpui_kit::InteractiveElement;
use gpui_kit::component::input::Search;
use gpui_kit::component::native_menu::NativeMenu;
use gpui_kit::component::{ActiveTheme, Icon, IconName, Sizable};
use gpui_kit::{
    AppContext, Context, Div, DragMoveEvent, IntoElement, MouseButton, MouseDownEvent,
    ParentElement, Pixels, Point, StatefulInteractiveElement, Styled, Window, div, img, px, rems,
};

use super::{CresoWorkspace, ExplorerPromptKind, StatusLevel};
use crate::actions::{
    ImageToolbarBottom, ImageToolbarTop, ModalSelectNext, ModalSelectPrev, SidebarExtendNext,
    SidebarExtendPrev, SidebarNewFile, SidebarNewFolder, SidebarSelectNext, SidebarSelectPrev,
    TogglePreviewTabs, ToggleStatusBarAutosave, ToggleStatusBarCursor, ToggleStatusBarEncoding,
    ToggleStatusBarFileDisplay, ToggleStatusBarFilePath, ToggleStatusBarGit,
    ToggleStatusBarGitIdentity, ToggleStatusBarLanguage, ToggleStatusBarLineEnding,
    ToggleStatusBarNotice, ToggleStatusBarSettings, ToggleStatusBarSoftWrap, ToggleStatusBarTheme,
    ToggleStatusBarZoom, ToggleTabCloseButton, ToggleTabIcons,
};
use crate::agent_panel::AgentDockResizeDrag;
use crate::app_state;
use crate::assets::APP_ICON_PATH;
use crate::git_panel::{GitPanelSection, SidebarTab};
use crate::split_view::{EmptyDragView, SidebarResizeDrag, TerminalResizeDrag};

impl CresoWorkspace {
    pub(super) fn render_dirty_guard_banner(
        &self,
        doc_id: DocumentId,
        cx: &Context<'_, Self>,
    ) -> Option<Div> {
        let doc = self.tabs.document(doc_id)?;
        let theme = cx.theme();
        let banner_surface = theme.secondary;
        let warning_border = theme.warning;
        let body_text = theme.foreground;
        let confirm_surface = theme.primary;
        let confirm_text = theme.primary_foreground;
        let discard_surface = theme.danger;
        let discard_text = theme.danger_foreground;
        let cancel_text = theme.muted_foreground;

        Some(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .px_3()
                .py_2()
                .bg(banner_surface)
                .border_b_1()
                .border_color(warning_border)
                .text_xs()
                .text_color(body_text)
                .child(format!(
                    "Save changes to “{}” before closing?",
                    doc.display_name()
                ))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .gap_2()
                        .child(
                            div()
                                .id("dirty-save-close")
                                .px_2()
                                .py_1()
                                .rounded_sm()
                                .cursor_pointer()
                                .bg(confirm_surface)
                                .text_color(confirm_text)
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.save_document(doc_id, true, window, cx);
                                }))
                                .child("Save & Close"),
                        )
                        .child(
                            div()
                                .id("dirty-discard-close")
                                .px_2()
                                .py_1()
                                .rounded_sm()
                                .cursor_pointer()
                                .bg(discard_surface)
                                .text_color(discard_text)
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.force_close_tab(doc_id, window, cx);
                                }))
                                .child("Discard"),
                        )
                        .child(
                            div()
                                .id("dirty-cancel-close")
                                .px_2()
                                .py_1()
                                .rounded_sm()
                                .cursor_pointer()
                                .text_color(cancel_text)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.pending_close = None;
                                    this.tab_bar.pending_close_queue.clear();
                                    this.tab_bar.pending_close_pane = None;
                                    cx.notify();
                                }))
                                .child("Cancel"),
                        ),
                ),
        )
    }

    pub(crate) fn render_welcome_screen(&self, cx: &Context<'_, Self>) -> Div {
        let theme = cx.theme();
        let heading_text = theme.foreground;
        let muted_text = theme.muted_foreground;
        let cta_surface = theme.primary;
        let cta_text = theme.primary_foreground;
        let alt_surface = theme.secondary;
        let alt_hover = theme.secondary_hover;
        let alt_text = theme.secondary_foreground;

        div()
            .flex()
            .flex_col()
            .flex_1()
            .size_full()
            .items_center()
            .justify_center()
            .gap_4()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_1()
                    .child(img(APP_ICON_PATH).size(rems(5.0)).flex_shrink_0())
                    .child(
                        div()
                            .text_2xl()
                            .text_color(heading_text)
                            .child(self.metadata.name()),
                    )
                    .child(div().text_sm().text_color(muted_text).child(
                        "Drag a folder into the window to open it, or drag a sidebar file to an edge to split the editor",
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap_2()
                    .child(
                        div()
                            .id("welcome-open-folder")
                            .px_4()
                            .py_2()
                            .rounded_md()
                            .cursor_pointer()
                            .bg(cta_surface)
                            .text_sm()
                            .text_color(cta_text)
                            .on_click(cx.listener(|_this, _, window, cx| {
                                Self::open_folder_dialog(window, cx);
                            }))
                            .child("Open Project Folder (⌘⇧O)"),
                    )
                    .child(
                        div()
                            .id("welcome-project-manager")
                            .px_4()
                            .py_2()
                            .rounded_md()
                            .cursor_pointer()
                            .bg(alt_surface)
                            .text_sm()
                            .text_color(alt_text)
                            .hover(move |s| s.bg(alt_hover))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_project_manager(window, cx);
                            }))
                            .child("Project Manager (⌘⇧P)"),
                    ),
            )
            .child(div().text_xs().text_color(muted_text).child(
                "⌘T Find File · ⌘Y Terminal · ⌘B Sidebar · ⌥↑/↓ Move Line · ⌘+/⌘- Zoom · ⌘, Settings",
            ))
    }

    pub(super) fn open_status_bar_context_menu(
        &self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let items = self.config.status_bar;
        NativeMenu::new()
            .menu_with_check("Git Branch", items.git_branch, Box::new(ToggleStatusBarGit))
            .menu_with_check(
                "Git Profile",
                items.git_identity,
                Box::new(ToggleStatusBarGitIdentity),
            )
            .menu_with_check(
                "File Path",
                items.file_path,
                Box::new(ToggleStatusBarFilePath),
            )
            .menu_with_check(
                "Status Messages",
                items.status_message,
                Box::new(ToggleStatusBarNotice),
            )
            .separator()
            .menu_with_check(
                "Cursor Position",
                items.cursor_position,
                Box::new(ToggleStatusBarCursor),
            )
            .menu_with_check(
                "Zoom Level",
                items.zoom_level,
                Box::new(ToggleStatusBarZoom),
            )
            .menu_with_check(
                "Encoding (UTF-8)",
                items.encoding,
                Box::new(ToggleStatusBarEncoding),
            )
            .menu_with_check(
                "Line Ending",
                items.line_ending,
                Box::new(ToggleStatusBarLineEnding),
            )
            .menu_with_check(
                "Language",
                items.language,
                Box::new(ToggleStatusBarLanguage),
            )
            .menu_with_check(
                "Autosave",
                items.autosave,
                Box::new(ToggleStatusBarAutosave),
            )
            .menu_with_check(
                "Soft Wrap",
                items.soft_wrap,
                Box::new(ToggleStatusBarSoftWrap),
            )
            .menu_with_check(
                "File Labels",
                items.file_display,
                Box::new(ToggleStatusBarFileDisplay),
            )
            .menu_with_check("Color Theme", items.theme, Box::new(ToggleStatusBarTheme))
            .separator()
            .menu_with_check(
                "Settings",
                items.settings,
                Box::new(ToggleStatusBarSettings),
            )
            .show(position, window, cx);
    }

    pub(super) fn render_status_right_toggles(&self, cx: &Context<'_, Self>) -> Div {
        let theme = cx.theme();
        let active_text = theme.foreground;
        let hover_surface = theme.secondary_hover;
        let items = self.config.status_bar;

        let mut row = div().flex().flex_row().items_center().gap_2();

        if items.autosave {
            row = row.child(
                div()
                    .id("status-autosave-toggle")
                    .px_1()
                    .rounded_sm()
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover_surface).text_color(active_text))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.toggle_autosave(cx);
                    }))
                    .child(if self.config.autosave {
                        "Auto: On"
                    } else {
                        "Auto: Off"
                    }),
            );
        }

        if items.soft_wrap {
            let active_wrap = self
                .active_focused_doc_id()
                .is_some_and(|id| self.effective_soft_wrap_for_doc(id));
            let wrap_label = if self.config.soft_wrap {
                "Wrap: On"
            } else if active_wrap {
                "Wrap: Auto"
            } else {
                "Wrap: Off"
            };
            row = row.child(
                div()
                    .id("status-wrap-toggle")
                    .px_1()
                    .rounded_sm()
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover_surface).text_color(active_text))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.toggle_soft_wrap(window, cx);
                    }))
                    .child(wrap_label),
            );
        }

        if items.file_display {
            let labels = format!("Labels: {}", self.config.file_display.display_name());
            row = row.child(
                div()
                    .id("status-file-display-toggle")
                    .px_1()
                    .rounded_sm()
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover_surface).text_color(active_text))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.toggle_file_display(cx);
                    }))
                    .child(labels),
            );
        }

        if items.theme {
            let theme_name = app_state::themes(cx)
                .get(self.active_theme_id())
                .map_or_else(
                    || self.config.theme_id.clone(),
                    |scheme| scheme.config.name.to_string(),
                );
            row = row.child(
                div()
                    .id("status-theme-picker")
                    .px_1()
                    .rounded_sm()
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover_surface).text_color(active_text))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_theme_picker(window, cx);
                    }))
                    .child(theme_name),
            );
        }

        if items.settings {
            row = row.child(
                div()
                    .id("status-settings-btn")
                    .flex()
                    .items_center()
                    .justify_center()
                    .p_0p5()
                    .rounded_sm()
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover_surface).text_color(active_text))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_settings_modal(window, cx);
                    }))
                    .child(Icon::new(IconName::Settings).small()),
            );
        }

        row
    }

    pub(super) fn render_status_right_controls(&self, cx: &Context<'_, Self>) -> Div {
        let theme = cx.theme();
        let active_text = theme.foreground;
        let hover_surface = theme.secondary_hover;
        let items = self.config.status_bar;

        let active_doc = self.active_focused_document();
        let mut row = div().flex().flex_row().items_center().gap_2p5();

        if items.cursor_position {
            let cursor_label = active_doc
                .and_then(|doc| self.editors.get(&doc.id()))
                .map_or_else(
                    || String::from("Ln 1, Col 1"),
                    |slot| {
                        let pos = slot.state.read(cx).cursor_position();
                        format!("Ln {}, Col {}", pos.line + 1, pos.character + 1)
                    },
                );
            row = row.child(div().child(cursor_label));
        }
        row = row.children(self.render_status_color_chip(cx));

        if items.zoom_level {
            let scale_label = format!("{:.0}%", self.config.ui_scale * 100.0);
            row = row.child(div().child(scale_label));
        }

        if items.encoding {
            row = row.child(div().child("UTF-8"));
        }

        if items.line_ending {
            let line_ending_label =
                active_doc.map_or(LineEnding::Lf.label(), |doc| doc.line_ending().label());
            row = row.child(
                div()
                    .id("status-eol-toggle")
                    .px_1()
                    .rounded_sm()
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover_surface).text_color(active_text))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.toggle_active_line_ending(window, cx);
                    }))
                    .child(line_ending_label),
            );
        }

        if items.language {
            let language_label = active_doc.map_or("—", |doc| {
                if doc.is_svg() {
                    "SVG"
                } else if doc.is_image() {
                    "Image"
                } else {
                    doc.language().display_name()
                }
            });
            row = row.child(
                div()
                    .id("status-lang-cycle")
                    .px_1()
                    .rounded_sm()
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover_surface).text_color(active_text))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.cycle_active_language(cx);
                    }))
                    .child(language_label),
            );
        }

        let (working_agents, pending_approvals) = self.agents.status_counts();
        let visible_chat_count = self.agents.visible_sessions().count();
        let ai_status_label = if pending_approvals > 0 {
            format!("✦ AI ({pending_approvals}!)")
        } else if working_agents > 0 {
            format!("✦ AI ({working_agents})")
        } else if visible_chat_count > 0 {
            format!("✦ AI ({visible_chat_count})")
        } else {
            String::from("✦ AI")
        };
        let ai_color = if pending_approvals > 0 {
            theme.warning
        } else if working_agents > 0
            || self.config.agent_dock_visible
            || self.agents.fullscreen_open
        {
            theme.primary
        } else {
            theme.muted_foreground
        };
        row = row.child(
            div()
                .id("status-ai-dock-toggle")
                .px_1p5()
                .rounded_sm()
                .cursor_pointer()
                .text_color(ai_color)
                .hover(move |s| s.bg(hover_surface).text_color(active_text))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.toggle_agent_dock(window, cx);
                }))
                .child(ai_status_label),
        );

        row.child(self.render_status_right_toggles(cx))
    }

    pub(super) fn render_status_git_badges(&self, cx: &Context<'_, Self>) -> Option<Div> {
        let summary = self.git_summary.as_ref()?;
        let theme = cx.theme();
        let active_text = theme.foreground;
        let hover_surface = theme.secondary_hover;
        let warning_color = theme.warning;

        let mut branch_label = format!("⎇ {}", summary.branch);
        if summary.ahead > 0 {
            let _ = write!(branch_label, " ↑{}", summary.ahead);
        }
        if summary.behind > 0 {
            let _ = write!(branch_label, " ↓{}", summary.behind);
        }
        let change_count = summary.total_changes();

        let mut row = div().flex().flex_row().items_center().gap_2().child(
            div()
                .id("status-git-branch")
                .px_1p5()
                .rounded_sm()
                .cursor_pointer()
                .text_color(active_text)
                .hover(move |s| s.bg(hover_surface))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.open_branch_switcher(window, cx);
                }))
                .child(branch_label),
        );

        if change_count > 0 {
            row = row.child(
                div()
                    .id("status-git-changes")
                    .px_1()
                    .rounded_sm()
                    .cursor_pointer()
                    .text_color(warning_color)
                    .hover(move |s| s.bg(hover_surface))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.config.sidebar_visible = true;
                        this.sidebar_tab = SidebarTab::Git;
                        this.refresh_git_async(window, cx);
                        cx.notify();
                    }))
                    .child(format!("±{change_count}")),
            );
        }

        Some(row)
    }

    pub(super) fn render_status_bar(&self, cx: &Context<'_, Self>) -> impl IntoElement {
        let theme = cx.theme();
        let bar_surface = theme.sidebar;
        let border_color = theme.border;
        let muted_text = theme.muted_foreground;
        let active_text = theme.foreground;
        let error_text = theme.danger;

        let items = self.config.status_bar;
        let mut left = div().flex().flex_row().items_center().gap_3();

        if items.git_branch
            && let Some(git_badges) = self.render_status_git_badges(cx)
        {
            left = left.child(git_badges);
        }

        if items.git_identity && self.git_repo.is_some() {
            let identity_label = self.active_git_profile_label();
            let hover_surface = cx.theme().secondary_hover;
            left = left.child(
                div()
                    .id("status-git-identity")
                    .px_1p5()
                    .rounded_sm()
                    .cursor_pointer()
                    .text_color(active_text)
                    .hover(move |s| s.bg(hover_surface))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_git_profile_picker(window, cx);
                    }))
                    .child(identity_label),
            );
        }

        if items.file_path {
            let left_path = self.active_focused_document().map_or_else(
                || {
                    self.active_project_name(cx).unwrap_or_else(|| {
                        format!("{} v{}", self.metadata.name(), self.metadata.version())
                    })
                },
                |doc| {
                    doc.path()
                        .map_or_else(|| doc.display_name(), |p| p.display().to_string())
                },
            );
            left = left.child(div().text_color(active_text).child(left_path));
        }

        if items.status_message
            && let Some(notice) = &self.status
        {
            let color = match notice.level {
                StatusLevel::Info => muted_text,
                StatusLevel::Error => error_text,
            };
            left = left.child(div().text_color(color).child(notice.message.clone()));
        }

        div()
            .id("workspace-status-bar")
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .h(rems(1.75))
            .px_3()
            .bg(bar_surface)
            .border_t_1()
            .border_color(border_color)
            .text_xs()
            .text_color(muted_text)
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    this.open_status_bar_context_menu(event.position, window, cx);
                }),
            )
            .child(left)
            .child(self.render_status_right_controls(cx))
    }

    pub(super) fn render_center_column(
        &self,
        reserve_traffic_lights: bool,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        let mut center_column = div()
            .id("center-editor-terminal-col")
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(0.0))
            .h_full()
            .on_drag_move::<TerminalResizeDrag>(cx.listener(
                |this, event: &DragMoveEvent<TerminalResizeDrag>, window, cx| {
                    let scale = this.config.ui_scale.max(0.5);
                    let raw_height = f32::from(event.bounds.bottom() - event.event.position.y);
                    this.config.set_terminal_height(raw_height / scale);
                    this.sync_terminal_grid_size(window, cx);
                    cx.notify();
                },
            ))
            .on_drop::<TerminalResizeDrag>(cx.listener(|this, _, _, cx| {
                this.persist_config_async(cx);
            }));

        if let Some(pending_id) = self.pending_close
            && let Some(banner) = self.render_dirty_guard_banner(pending_id, cx)
        {
            center_column = center_column.child(banner);
        }

        if self.agents.fullscreen_open {
            center_column =
                center_column.child(self.render_agent_fullscreen_view(reserve_traffic_lights, cx));
        } else if let Some(diff_view) = &self.active_diff {
            center_column = center_column.child(Self::render_diff_pane(diff_view, cx));
        } else {
            center_column = center_column.child(
                div()
                    .flex()
                    .flex_1()
                    .min_h(px(0.0))
                    .size_full()
                    .child(self.render_split_editor_tree(reserve_traffic_lights, cx)),
            );
        }

        if self.terminal_open {
            center_column = center_column.child(self.render_terminal_panel(cx));
        }

        center_column
    }

    pub(super) fn render_main_horizontal_area(
        &self,
        is_fullscreen: bool,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        let show_agent_dock = self.config.agent_dock_visible && !self.agents.fullscreen_open;
        let agent_dock_side = self.config.agent_dock_position();
        let left_panel_visible = (self.config.sidebar_visible
            && self.config.sidebar_position == SidebarPosition::Left)
            || (show_agent_dock && agent_dock_side == SidebarPosition::Left);
        let reserve_editor_traffic_lights = !is_fullscreen && !left_panel_visible;
        let center_column = self.render_center_column(reserve_editor_traffic_lights, cx);

        let mut main_row = div()
            .id("workspace-main-row")
            .flex()
            .flex_row()
            .flex_1()
            .min_h(px(0.0))
            .w_full()
            .on_drag_move::<SidebarResizeDrag>(cx.listener(
                |this, event: &DragMoveEvent<SidebarResizeDrag>, window, cx| {
                    let scale = this.config.ui_scale.max(0.5);
                    let raw_width = match this.config.sidebar_position {
                        SidebarPosition::Left => {
                            f32::from(event.event.position.x - event.bounds.origin.x)
                        }
                        SidebarPosition::Right => {
                            f32::from(event.bounds.right() - event.event.position.x)
                        }
                    };
                    this.config.set_sidebar_width(raw_width / scale);
                    this.sync_terminal_grid_size(window, cx);
                    cx.notify();
                },
            ))
            .on_drop::<SidebarResizeDrag>(cx.listener(|this, _, _, cx| {
                this.persist_config_async(cx);
            }))
            .on_drag_move::<AgentDockResizeDrag>(cx.listener(
                |this, event: &DragMoveEvent<AgentDockResizeDrag>, window, cx| {
                    let scale = this.config.ui_scale.max(0.5);
                    let raw_width = match this.config.agent_dock_position() {
                        SidebarPosition::Left => {
                            f32::from(event.event.position.x - event.bounds.origin.x)
                        }
                        SidebarPosition::Right => {
                            f32::from(event.bounds.right() - event.event.position.x)
                        }
                    };
                    this.config.set_agent_dock_width(raw_width / scale);
                    this.sync_terminal_grid_size(window, cx);
                    cx.notify();
                },
            ))
            .on_drop::<AgentDockResizeDrag>(cx.listener(|this, _, _, cx| {
                this.persist_config_async(cx);
            }));

        let theme = cx.theme();
        let border_color = theme.border;
        let accent_color = theme.primary;

        // Mount left-side panel first (either Sidebar or mirrored Agent Dock).
        if self.config.sidebar_visible && self.config.sidebar_position == SidebarPosition::Left {
            main_row = main_row
                .child(self.render_sidebar(is_fullscreen, cx))
                .child(Self::render_dock_resizer(
                    "sidebar-resize-handle",
                    SidebarResizeDrag,
                    border_color,
                    accent_color,
                ));
        } else if show_agent_dock && agent_dock_side == SidebarPosition::Left {
            main_row = main_row
                .child(self.render_agent_dock(is_fullscreen, cx))
                .child(Self::render_dock_resizer(
                    "agent-dock-resize-handle",
                    AgentDockResizeDrag,
                    border_color,
                    accent_color,
                ));
        }

        main_row = main_row.child(center_column);

        // Mount right-side panel last (always opposite the left panel).
        if self.config.sidebar_visible && self.config.sidebar_position == SidebarPosition::Right {
            main_row = main_row
                .child(Self::render_dock_resizer(
                    "sidebar-resize-handle",
                    SidebarResizeDrag,
                    border_color,
                    accent_color,
                ))
                .child(self.render_sidebar(is_fullscreen, cx));
        } else if show_agent_dock && agent_dock_side == SidebarPosition::Right {
            main_row = main_row
                .child(Self::render_dock_resizer(
                    "agent-dock-resize-handle",
                    AgentDockResizeDrag,
                    border_color,
                    accent_color,
                ))
                .child(self.render_agent_dock(is_fullscreen, cx));
        }

        main_row
    }

    pub(super) fn render_dock_resizer<D: 'static>(
        id: &'static str,
        drag: D,
        border_color: gpui_kit::Hsla,
        accent_color: gpui_kit::Hsla,
    ) -> impl IntoElement {
        div()
            .id(id)
            .flex()
            .items_center()
            .justify_center()
            .w(px(6.0))
            .h_full()
            .flex_shrink_0()
            .cursor_col_resize()
            .hover(move |s| s.bg(accent_color.opacity(0.25)))
            .on_drag(drag, |_, _, _, cx| cx.new(|_| EmptyDragView))
            .child(div().w(px(1.0)).h_full().bg(border_color))
    }

    pub(super) fn on_search_in_file(
        &mut self,
        _: &Search,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if let Some(doc_id) = self.active_focused_doc_id() {
            self.open_file_find(doc_id, window, cx);
        }
    }

    pub(super) fn attach_sidebar_and_modal_actions(root: Div, cx: &Context<'_, Self>) -> Div {
        let root = root
            .on_action(cx.listener(|this, _: &SidebarNewFile, window, cx| {
                this.begin_explorer_prompt(ExplorerPromptKind::NewFile, window, cx);
            }))
            .on_action(cx.listener(|this, _: &SidebarNewFolder, window, cx| {
                this.begin_explorer_prompt(ExplorerPromptKind::NewDirectory, window, cx);
            }))
            .on_action(cx.listener(Self::on_sidebar_rename))
            .on_action(cx.listener(Self::on_sidebar_delete))
            .on_action(cx.listener(Self::on_sidebar_reveal_in_finder))
            .on_action(cx.listener(Self::on_sidebar_copy))
            .on_action(cx.listener(Self::on_sidebar_paste))
            .on_action(cx.listener(Self::on_sidebar_duplicate))
            .on_action(cx.listener(Self::on_git_stage_selected))
            .on_action(cx.listener(Self::on_git_unstage_selected))
            .on_action(cx.listener(Self::on_git_discard_selected))
            .on_action(cx.listener(Self::on_git_ours_selected))
            .on_action(cx.listener(Self::on_git_theirs_selected))
            .on_action(cx.listener(Self::on_git_open_selected))
            .on_action(cx.listener(|this, _: &SidebarSelectPrev, _, cx| {
                this.move_sidebar_selection(-1, false, cx);
            }))
            .on_action(cx.listener(|this, _: &SidebarSelectNext, _, cx| {
                this.move_sidebar_selection(1, false, cx);
            }))
            .on_action(cx.listener(|this, _: &SidebarExtendPrev, _, cx| {
                this.move_sidebar_selection(-1, true, cx);
            }))
            .on_action(cx.listener(|this, _: &SidebarExtendNext, _, cx| {
                this.move_sidebar_selection(1, true, cx);
            }))
            .on_action(cx.listener(|this, _: &ModalSelectPrev, window, cx| {
                this.move_modal_selection(-1, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ModalSelectNext, window, cx| {
                this.move_modal_selection(1, window, cx);
            }));
        Self::attach_status_bar_actions(root, cx)
    }

    fn attach_status_bar_actions(root: Div, cx: &Context<'_, Self>) -> Div {
        root.on_action(cx.listener(|this, _: &ToggleStatusBarGit, _, cx| {
            this.config.status_bar.git_branch = !this.config.status_bar.git_branch;
            this.persist_config_async(cx);
            cx.notify();
        }))
        .on_action(cx.listener(|this, _: &ToggleStatusBarGitIdentity, _, cx| {
            this.config.status_bar.git_identity = !this.config.status_bar.git_identity;
            this.persist_config_async(cx);
            cx.notify();
        }))
        .on_action(cx.listener(|this, _: &ToggleStatusBarFilePath, _, cx| {
            this.config.status_bar.file_path = !this.config.status_bar.file_path;
            this.persist_config_async(cx);
            cx.notify();
        }))
        .on_action(cx.listener(|this, _: &ToggleStatusBarNotice, _, cx| {
            this.config.status_bar.status_message = !this.config.status_bar.status_message;
            this.persist_config_async(cx);
            cx.notify();
        }))
        .on_action(cx.listener(|this, _: &ToggleStatusBarCursor, _, cx| {
            this.config.status_bar.cursor_position = !this.config.status_bar.cursor_position;
            this.persist_config_async(cx);
            cx.notify();
        }))
        .on_action(cx.listener(|this, _: &ToggleStatusBarZoom, _, cx| {
            this.config.status_bar.zoom_level = !this.config.status_bar.zoom_level;
            this.persist_config_async(cx);
            cx.notify();
        }))
        .on_action(cx.listener(|this, _: &ToggleStatusBarEncoding, _, cx| {
            this.config.status_bar.encoding = !this.config.status_bar.encoding;
            this.persist_config_async(cx);
            cx.notify();
        }))
        .on_action(cx.listener(|this, _: &ToggleStatusBarLineEnding, _, cx| {
            this.config.status_bar.line_ending = !this.config.status_bar.line_ending;
            this.persist_config_async(cx);
            cx.notify();
        }))
        .on_action(cx.listener(|this, _: &ToggleStatusBarLanguage, _, cx| {
            this.config.status_bar.language = !this.config.status_bar.language;
            this.persist_config_async(cx);
            cx.notify();
        }))
        .on_action(cx.listener(|this, _: &ToggleStatusBarAutosave, _, cx| {
            this.config.status_bar.autosave = !this.config.status_bar.autosave;
            this.persist_config_async(cx);
            cx.notify();
        }))
        .on_action(cx.listener(|this, _: &ToggleStatusBarSoftWrap, _, cx| {
            this.config.status_bar.soft_wrap = !this.config.status_bar.soft_wrap;
            this.persist_config_async(cx);
            cx.notify();
        }))
        .on_action(cx.listener(|this, _: &ToggleStatusBarFileDisplay, _, cx| {
            this.config.status_bar.file_display = !this.config.status_bar.file_display;
            this.persist_config_async(cx);
            cx.notify();
        }))
        .on_action(cx.listener(|this, _: &ToggleStatusBarTheme, _, cx| {
            this.config.status_bar.theme = !this.config.status_bar.theme;
            this.persist_config_async(cx);
            cx.notify();
        }))
        .on_action(cx.listener(|this, _: &ToggleStatusBarSettings, _, cx| {
            this.config.status_bar.settings = !this.config.status_bar.settings;
            this.persist_config_async(cx);
            cx.notify();
        }))
    }

    pub(super) fn attach_toolbar_and_tab_actions(root: Div, cx: &Context<'_, Self>) -> Div {
        root.on_action(cx.listener(|this, _: &ImageToolbarTop, _, cx| {
            this.set_image_toolbar_position(ImageToolbarPosition::Top, cx);
        }))
        .on_action(cx.listener(|this, _: &ImageToolbarBottom, _, cx| {
            this.set_image_toolbar_position(ImageToolbarPosition::Bottom, cx);
        }))
        .on_action(cx.listener(|this, _: &ToggleTabIcons, _, cx| {
            this.toggle_tab_icons(cx);
        }))
        .on_action(cx.listener(|this, _: &ToggleTabCloseButton, _, cx| {
            this.toggle_tab_close_button(cx);
        }))
        .on_action(cx.listener(|this, _: &TogglePreviewTabs, _, cx| {
            this.toggle_preview_tabs(cx);
        }))
        .on_action(cx.listener(Self::on_open_markdown_preview))
    }
}

impl CresoWorkspace {
    pub(super) fn flush_pending_ai_commit_message(
        &mut self,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(message) = self.pending_ai_commit_text.take() else {
            return;
        };
        self.git_commit_input
            .update(cx, |input, cx| input.set_value(&message, window, cx));
        self.git_panel_section = GitPanelSection::Changes;
        self.config.sidebar_visible = true;
        self.sidebar_tab = SidebarTab::Git;
    }

    /// Stacks app / CLI update toasts in the bottom-right corner.
    pub(super) fn render_corner_toasts(&self, cx: &Context<'_, Self>) -> Option<impl IntoElement> {
        #[cfg(target_os = "macos")]
        let app_toast = crate::updater::render_toast_card(cx);
        #[cfg(not(target_os = "macos"))]
        let app_toast = None::<Div>;
        let cli_toast = self.render_cli_update_toast(cx);
        if app_toast.is_none() && cli_toast.is_none() {
            return None;
        }

        let mut stack = div()
            .id("corner-toast-stack")
            .occlude()
            .absolute()
            .right_3()
            .bottom_8()
            .flex()
            .flex_col()
            .gap_2()
            .items_end()
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .on_click(|_, _, cx| cx.stop_propagation());
        if let Some(toast) = app_toast {
            stack = stack.child(toast);
        }
        if let Some(toast) = cli_toast {
            stack = stack.child(toast);
        }
        Some(stack)
    }
}
