//! Sidebar rendering: mode switcher (Files / Search / Git), project explorer with
//! Shift/Cmd multi-select, open-file accent, `Enter` rename prompt, and draggable
//! files.

use std::path::{Path, PathBuf};

use creso_core::{Document, SidebarPosition};
use creso_projects::FlatTreeRow;
use gpui_kit::assets::IconName as LucideIcon;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, Paste};
use gpui_kit::component::{ActiveTheme, Icon, Selectable, Sizable};
use gpui_kit::{
    AnyElement, AppContext, ClickEvent, Context, Div, ExternalPaths, InteractiveElement,
    IntoElement, MouseButton, MouseDownEvent, ParentElement, StatefulInteractiveElement, Styled,
    div, px, rems, uniform_list,
};

use crate::actions::{SIDEBAR_TREE_CONTEXT, SidebarPasteFiles};
use crate::git_panel::SidebarTab;
use crate::split_view::{DragBadgeView, DraggedSidebarFiles};
use crate::window_chrome::left_panel_drag_strip;
use crate::workspace::sidebar::{inline_prompt_placement, sidebar_drop_destination};
use crate::workspace::{CresoWorkspace, ExplorerPromptKind};

/// Visual state of a single file-tree row in the sidebar.
#[derive(Clone, Copy)]
struct TreeRowState {
    /// Accent when the row is selected and/or the open editor file.
    accent: bool,
    /// True when the row is in `selected_tree_paths` (drags / multi-ops).
    selected: bool,
    focused: bool,
}

/// Whether an explorer row should paint the accent.
///
/// The open editor file is always accented. Explicit selection (including
/// multi-select) is accented too. Callers must sync the sidebar selection when
/// switching tabs so a leftover single selection cannot mark a second file.
pub(crate) const fn explorer_row_has_accent(row_selected: bool, is_active_file: bool) -> bool {
    row_selected || is_active_file
}

/// Horizontal step per tree nesting level in `rem`.
const DEPTH_STEP_REMS: f32 = 0.875;
/// Uniform row height for explorer tree rows.
const TREE_ROW_HEIGHT_REMS: f32 = 1.625;
/// Base left inset for depth-0 rows in `rem`.
const BASE_INDENT_REMS: f32 = 0.375;

/// Converts a tree nesting depth into a scalable horizontal indentation offset in `rem`.
pub(crate) fn depth_indent_rems(depth: usize) -> gpui_kit::Rems {
    let clamped = u16::try_from(depth.min(16)).unwrap_or(16);
    rems(f32::mul_add(
        f32::from(clamped),
        DEPTH_STEP_REMS,
        BASE_INDENT_REMS,
    ))
}

/// Horizontal offset in `rem` for the vertical indent guide line belonging to ancestor `level`.
fn indent_guide_rems(level: usize) -> gpui_kit::Rems {
    let clamped = u16::try_from(level.min(16)).unwrap_or(16);
    rems(f32::mul_add(
        f32::from(clamped),
        DEPTH_STEP_REMS,
        BASE_INDENT_REMS + 0.4375,
    ))
}

impl CresoWorkspace {
    pub(crate) fn toggle_explorer_gitignore(&mut self, cx: &mut Context<'_, Self>) {
        self.config.explorer_respect_gitignore = !self.config.explorer_respect_gitignore;
        self.persist_config_async(cx);
        self.refresh_explorer_ignore_rules(cx);
        self.set_info(if self.config.explorer_respect_gitignore {
            "Explorer .gitignore: On"
        } else {
            "Explorer .gitignore: Off (showing ignored files)"
        });
        cx.notify();
    }

    pub(crate) fn render_sidebar(&self, is_fullscreen: bool, cx: &Context<'_, Self>) -> Div {
        let theme = cx.theme();
        let sidebar_surface = theme.sidebar;
        let border_color = theme.border;
        let scaled_width = px(self.config.sidebar_width * self.config.ui_scale);

        let reserve_left_drag_strip =
            !is_fullscreen && self.config.sidebar_position == SidebarPosition::Left;

        let mut container = div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .w(scaled_width)
            .h_full()
            .bg(sidebar_surface)
            .border_color(border_color)
            .px_2p5()
            .pb_2p5()
            .pt(if reserve_left_drag_strip {
                px(0.0)
            } else {
                px(8.0)
            })
            .gap_2();

        container = match self.config.sidebar_position {
            SidebarPosition::Right => container.border_l_1(),
            SidebarPosition::Left => container.border_r_1(),
        };

        if reserve_left_drag_strip {
            container = container.child(left_panel_drag_strip("sidebar-window-drag-strip"));
        }

        container = container.child(self.render_sidebar_tab_switcher(cx));

        match self.sidebar_tab {
            SidebarTab::Files => {
                if self.project_tree.is_some() {
                    container = container.child(self.render_explorer_toolbar(cx));
                } else {
                    container = container.child(self.render_no_project_actions(cx));
                }
                if let Some(delete_bar) = self.render_delete_confirm_bar(cx) {
                    container = container.child(delete_bar);
                }
                container.child(self.render_file_tree_section(cx))
            }
            SidebarTab::Search => container.child(self.render_search_panel(cx)),
            SidebarTab::Projects => container.child(self.render_projects_panel(cx)),
            SidebarTab::Git => container.child(self.render_git_panel(cx)),
            SidebarTab::Extensions => container.child(self.render_extensions_panel(cx)),
            SidebarTab::Extension => container.child(self.render_extension_panel(cx)),
        }
    }

    fn render_sidebar_tab_switcher(&self, cx: &Context<'_, Self>) -> Div {
        let button = |id, icon, label: String, active| {
            Button::new(id)
                .icon(Icon::default().path(icon))
                .tooltip(label)
                .ghost()
                .small()
                .selected(active)
                .flex_1()
        };
        let changes = self.total_git_changes();
        div()
            .flex()
            .flex_wrap()
            .gap_1()
            .child(
                button(
                    "sidebar-tab-files",
                    "sidebar/files.svg",
                    "Files".into(),
                    self.sidebar_tab == SidebarTab::Files,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.sidebar_tab = SidebarTab::Files;
                    cx.notify();
                })),
            )
            .child(
                button(
                    "sidebar-tab-search",
                    "sidebar/search.svg",
                    "Search (⌘⇧F)".into(),
                    self.sidebar_tab == SidebarTab::Search,
                )
                .on_click(cx.listener(|this, _, window, cx| this.focus_project_search(window, cx))),
            )
            .child(
                button(
                    "sidebar-tab-projects",
                    "sidebar/folder.svg",
                    "Projects (⌘⇧P)".into(),
                    self.sidebar_tab == SidebarTab::Projects,
                )
                .on_click(cx.listener(|this, _, window, cx| this.open_project_manager(window, cx))),
            )
            .child(
                button(
                    "sidebar-tab-git",
                    "sidebar/source-control.svg",
                    if changes == 1 {
                        "Source Control (1 change)".into()
                    } else {
                        format!("Source Control ({changes} changes)")
                    },
                    self.sidebar_tab == SidebarTab::Git,
                )
                .on_click(cx.listener(|this, _, window, cx| this.open_git_panel(window, cx))),
            )
            .children(self.render_extension_buttons(cx))
    }

    fn render_no_project_actions(&self, cx: &Context<'_, Self>) -> Div {
        let theme = cx.theme();
        let button_surface = theme.secondary;
        let button_hover = theme.secondary_hover;
        let button_text = theme.secondary_foreground;
        let muted_color = theme.muted_foreground;

        let _ = self;
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap_1()
                    .child(
                        div()
                            .id("sidebar-open-folder-btn")
                            .flex_1()
                            .flex()
                            .items_center()
                            .justify_center()
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .bg(button_surface)
                            .text_xs()
                            .text_color(button_text)
                            .cursor_pointer()
                            .hover(move |s| s.bg(button_hover))
                            .on_click(cx.listener(|_this, _, window, cx| {
                                Self::open_folder_dialog(window, cx);
                            }))
                            .child("Open Folder"),
                    )
                    .child(
                        div()
                            .id("sidebar-demo-btn")
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .bg(button_surface)
                            .text_xs()
                            .text_color(button_text)
                            .cursor_pointer()
                            .hover(move |s| s.bg(button_hover))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_demo_tabs(window, cx);
                            }))
                            .child("Demo"),
                    ),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(muted_color)
                    .child("Drag a folder into the window to open it."),
            )
    }

    fn render_explorer_toolbar(&self, cx: &Context<'_, Self>) -> Div {
        let showing_ignored = !self.config.explorer_respect_gitignore;
        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_end()
            .flex_shrink_0()
            .gap_0p5()
            .child(
                Button::new("explorer-new-file")
                    .icon(Icon::new(LucideIcon::FilePlus))
                    .tooltip("New File")
                    .ghost()
                    .xsmall()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.begin_explorer_prompt(ExplorerPromptKind::NewFile, window, cx);
                    })),
            )
            .child(
                Button::new("explorer-new-dir")
                    .icon(Icon::new(LucideIcon::FolderPlus))
                    .tooltip("New Folder")
                    .ghost()
                    .xsmall()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.begin_explorer_prompt(ExplorerPromptKind::NewDirectory, window, cx);
                    })),
            )
            .child(
                Button::new("explorer-collapse-all")
                    .icon(Icon::new(LucideIcon::ListCollapse))
                    .tooltip("Collapse All Folders")
                    .ghost()
                    .xsmall()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.collapse_all_explorer_folders(window, cx);
                    })),
            )
            .child(
                Button::new("explorer-gitignore-toggle")
                    .icon(Icon::new(if showing_ignored {
                        LucideIcon::Eye
                    } else {
                        LucideIcon::EyeOff
                    }))
                    .tooltip(if showing_ignored {
                        "Ignored files are visible. Click to hide ignored files."
                    } else {
                        "Ignored files are hidden. Click to show ignored files."
                    })
                    .ghost()
                    .xsmall()
                    .selected(showing_ignored)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.toggle_explorer_gitignore(cx);
                    })),
            )
    }

    fn render_delete_confirm_bar(&self, cx: &Context<'_, Self>) -> Option<Div> {
        if self.pending_delete.is_empty() {
            return None;
        }
        let theme = cx.theme();
        let panel_surface = theme.secondary;
        let danger_surface = theme.danger;
        let danger_text = theme.danger_foreground;
        let body_text = theme.foreground;
        let muted_text = theme.muted_foreground;

        let prompt_label = if self.pending_delete.len() == 1 {
            let name = self
                .pending_delete
                .first()
                .and_then(|p| p.file_name())
                .and_then(|n| n.to_str())
                .unwrap_or("Item");
            format!("Permanently delete “{name}”?")
        } else {
            format!("Permanently delete {} items?", self.pending_delete.len())
        };

        Some(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .p_2()
                .rounded_md()
                .bg(panel_surface)
                .border_1()
                .border_color(danger_surface)
                .child(div().text_xs().text_color(body_text).child(prompt_label))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .gap_2()
                        .child(
                            div()
                                .id("confirm-delete-entry")
                                .px_2()
                                .py_0p5()
                                .rounded_sm()
                                .bg(danger_surface)
                                .text_xs()
                                .text_color(danger_text)
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.confirm_delete_entries(window, cx);
                                }))
                                .child("Delete"),
                        )
                        .child(
                            div()
                                .id("cancel-delete-entry")
                                .px_2()
                                .py_0p5()
                                .rounded_sm()
                                .text_xs()
                                .text_color(muted_text)
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.pending_delete.clear();
                                    cx.notify();
                                }))
                                .child("Cancel"),
                        ),
                ),
        )
    }

    fn render_file_tree_section(&self, cx: &Context<'_, Self>) -> Div {
        let muted_color = cx.theme().muted_foreground;

        let Some(tree) = &self.project_tree else {
            return div().flex_1();
        };
        let root_drop_move = tree.root_path.clone();
        let root_drop_import = tree.root_path.clone();
        let drop_bg = cx.theme().primary.opacity(0.28);
        let mut inner = div()
            .id("file-tree-scroll-inner")
            .track_focus(&self.sidebar_focus_handle)
            .key_context(SIDEBAR_TREE_CONTEXT)
            .on_action(cx.listener(Self::on_sidebar_undo))
            .on_action(cx.listener(Self::on_sidebar_redo))
            .on_action(cx.listener(|this, _: &Paste, window, cx| {
                if this.sidebar_focus_handle.is_focused(window) {
                    this.on_sidebar_paste(&SidebarPasteFiles, window, cx);
                } else {
                    cx.propagate();
                }
            }))
            .flex()
            .flex_col()
            .size_full()
            .min_h(px(0.0))
            .overflow_hidden()
            .on_drop::<DraggedSidebarFiles>(cx.listener(
                move |this, drag: &DraggedSidebarFiles, window, cx| {
                    this.move_sidebar_entries_into_dir(
                        drag.paths.clone(),
                        root_drop_move.clone(),
                        window,
                        cx,
                    );
                },
            ))
            .drag_over::<ExternalPaths>(move |style, _, _, _| style.bg(drop_bg))
            .on_drop::<ExternalPaths>(cx.listener(
                move |this, paths: &ExternalPaths, window, cx| {
                    cx.stop_propagation();
                    this.import_external_paths_into_dir(
                        paths.paths().to_vec(),
                        root_drop_import.clone(),
                        window,
                        cx,
                    );
                },
            ));

        let row_count = self.explorer.rows().len();
        let root_error = tree.listing_error(&tree.root_path);
        if let Some(prompt_list) = self.render_file_tree_inline_prompt_list(cx) {
            inner = inner.child(prompt_list);
        } else if row_count == 0 {
            inner = inner.child(div().px_2().py_1().text_xs().text_color(muted_color).child(
                root_error.map_or_else(|| "Folder is empty".to_owned(), ToString::to_string),
            ));
        } else {
            inner = inner.child(
                uniform_list(
                    "file-tree-rows",
                    row_count,
                    cx.processor(|ws, range: std::ops::Range<usize>, _, cx| {
                        let active_path = ws.active_focused_document().and_then(Document::path);
                        range
                            .filter_map(|index| {
                                let row = ws.explorer.rows().get(index)?;
                                Some(ws.render_tree_row(
                                    index,
                                    row,
                                    ws.tree_row_state(row, active_path),
                                    cx,
                                ))
                            })
                            .collect()
                    }),
                )
                .size_full()
                .min_h(px(0.0))
                .track_scroll(&self.sidebar_scroll),
            );
        }

        div().flex_1().min_h(px(0.0)).w_full().child(inner)
    }

    fn render_file_tree_inline_prompt_list(&self, cx: &Context<'_, Self>) -> Option<AnyElement> {
        let prompt = self.explorer_prompt.as_ref()?;
        let root = &self.project_tree.as_ref()?.root_path;
        let rows = self.explorer.rows();
        let placement = inline_prompt_placement(rows, root, prompt.kind, &prompt.target_path)?;
        let active_path = self.active_focused_document().and_then(Document::path);

        // Mount the input in the regular layout and share the virtual list's scroll offset.
        let scroll = self.sidebar_scroll.0.borrow().base_handle.clone();
        let mut list = div()
            .id("file-tree-inline-prompt")
            .flex()
            .flex_col()
            .size_full()
            .min_h(px(0.0))
            .overflow_y_scroll()
            .track_scroll(&scroll);

        for (index, row) in rows.iter().enumerate() {
            if index == placement.index {
                if placement.replaces_row {
                    list = list.child(self.render_inline_rename_row(index, row, cx));
                    continue;
                }
                list = list.child(self.render_inline_create_row(placement.depth, prompt.kind, cx));
            }
            list = list.child(self.render_tree_row(
                index,
                row,
                self.tree_row_state(row, active_path),
                cx,
            ));
        }
        if !placement.replaces_row && placement.index == rows.len() {
            list = list.child(self.render_inline_create_row(placement.depth, prompt.kind, cx));
        }
        Some(list.into_any_element())
    }

    fn render_inline_rename_row(
        &self,
        index: usize,
        row: &FlatTreeRow,
        cx: &Context<'_, Self>,
    ) -> AnyElement {
        let Some(prompt) = self.explorer_prompt.as_ref() else {
            return div().into_any_element();
        };
        let theme = cx.theme();
        let selected_surface = theme.sidebar_accent;
        let focus_ring = theme.primary;

        Self::attach_indent_guides(
            div()
                .id(("tree-row-rename", index))
                .h(rems(TREE_ROW_HEIGHT_REMS))
                .flex_shrink_0()
                .relative()
                .flex()
                .flex_row()
                .items_center()
                .pl(depth_indent_rems(row.depth))
                .pr_1()
                .py_0p5()
                .rounded_sm()
                .border_1()
                .border_color(focus_ring)
                .bg(selected_surface)
                .gap_1p5(),
            row.depth,
            theme.border.opacity(0.65),
        )
        .child(
            div()
                .flex()
                .items_center()
                .justify_center()
                .flex_shrink_0()
                .mt(rems(0.0625))
                .child(self.tree_icon(row, cx)),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .child(Input::new(&prompt.input).small()),
        )
        .into_any_element()
    }

    fn render_inline_create_row(
        &self,
        depth: usize,
        kind: ExplorerPromptKind,
        cx: &Context<'_, Self>,
    ) -> AnyElement {
        let Some(prompt) = self.explorer_prompt.as_ref() else {
            return div().into_any_element();
        };
        let theme = cx.theme();
        let selected_surface = theme.sidebar_accent;
        let focus_ring = theme.primary;
        let icon = match kind {
            ExplorerPromptKind::NewDirectory => LucideIcon::FolderPlus,
            ExplorerPromptKind::NewFile | ExplorerPromptKind::Rename => LucideIcon::FilePlus,
        };

        Self::attach_indent_guides(
            div()
                .id("tree-row-create")
                .h(rems(TREE_ROW_HEIGHT_REMS))
                .flex_shrink_0()
                .relative()
                .flex()
                .flex_row()
                .items_center()
                .pl(depth_indent_rems(depth))
                .pr_1()
                .py_0p5()
                .rounded_sm()
                .border_1()
                .border_color(focus_ring)
                .bg(selected_surface)
                .gap_1p5(),
            depth,
            theme.border.opacity(0.65),
        )
        .child(
            div()
                .flex()
                .items_center()
                .justify_center()
                .flex_shrink_0()
                .mt(rems(0.0625))
                .child(Icon::new(icon).text_sm()),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .child(Input::new(&prompt.input).small()),
        )
        .into_any_element()
    }

    fn tree_row_state(&self, row: &FlatTreeRow, active_path: Option<&Path>) -> TreeRowState {
        let matches_path = |path: &Path| {
            row.path == path || row.segments.iter().any(|segment| segment.path == path)
        };
        let selected = self.selected_tree_paths.contains(&row.path)
            || row
                .segments
                .iter()
                .any(|segment| self.selected_tree_paths.contains(&segment.path));
        let resolved_active = active_path.and_then(|path| self.resolve_sidebar_path(path));
        let is_active_file = resolved_active
            .as_deref()
            .is_some_and(|path| path == row.path);
        TreeRowState {
            accent: explorer_row_has_accent(selected, is_active_file),
            selected,
            focused: self.focused_tree_path.as_deref().is_some_and(matches_path),
        }
    }

    fn collect_row_drag_paths(&self, path: &Path, is_selected: bool) -> Vec<PathBuf> {
        if is_selected && self.selected_tree_paths.len() > 1 {
            let mut multi: Vec<PathBuf> = self.selected_tree_paths.iter().cloned().collect();
            multi.sort();
            if !multi.is_empty() {
                return multi;
            }
        }
        vec![path.to_path_buf()]
    }

    fn render_compact_folder_segments(
        &self,
        row_index: usize,
        row: &FlatTreeRow,
        cx: &Context<'_, Self>,
    ) -> Div {
        let theme = cx.theme();
        let drop_bg = theme.primary.opacity(0.28);
        let segment_hover = theme.secondary_hover;
        let focused_seg_bg = theme.primary.opacity(0.18);
        let muted = theme.muted_foreground;
        let leaf_path = row.path.clone();
        let seg_count = row.segments.len();

        let mut container = div().flex().flex_row().items_center().overflow_hidden();

        for (seg_idx, segment) in row.segments.iter().enumerate() {
            if seg_idx > 0 {
                container = container.child(
                    div()
                        .text_xs()
                        .line_height(rems(1.0))
                        .text_color(muted)
                        .child("/"),
                );
            }
            let seg_path_drop = segment.path.clone();
            let seg_path_import = segment.path.clone();
            let seg_path_click = segment.path.clone();
            let seg_path_ctx = segment.path.clone();
            let leaf_for_click = leaf_path.clone();
            let is_last = seg_idx + 1 == seg_count;
            let is_focused_seg = self
                .focused_tree_path
                .as_deref()
                .is_some_and(|p| p == segment.path);
            let seg_id = (row_index << 8) ^ seg_idx;

            let mut seg_div = div()
                .id(("tree-seg", seg_id))
                .px_0p5()
                .rounded_sm()
                .text_xs()
                .line_height(rems(1.0))
                .hover(move |s| s.bg(segment_hover))
                .drag_over::<DraggedSidebarFiles>(move |style, _, _, _| style.bg(drop_bg))
                .on_drop::<DraggedSidebarFiles>(cx.listener(
                    move |this, drag: &DraggedSidebarFiles, window, cx| {
                        cx.stop_propagation();
                        this.move_sidebar_entries_into_dir(
                            drag.paths.clone(),
                            seg_path_drop.clone(),
                            window,
                            cx,
                        );
                    },
                ))
                .drag_over::<ExternalPaths>(move |style, _, _, _| style.bg(drop_bg))
                .on_drop::<ExternalPaths>(cx.listener(
                    move |this, paths: &ExternalPaths, window, cx| {
                        cx.stop_propagation();
                        this.import_external_paths_into_dir(
                            paths.paths().to_vec(),
                            seg_path_import.clone(),
                            window,
                            cx,
                        );
                    },
                ))
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        this.open_sidebar_context_menu(&seg_path_ctx, event.position, window, cx);
                    }),
                )
                .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                    cx.stop_propagation();
                    this.handle_sidebar_compact_segment_click(
                        &seg_path_click,
                        &leaf_for_click,
                        is_last,
                        event,
                        window,
                        cx,
                    );
                }))
                .child(segment.name.clone());

            if is_focused_seg {
                seg_div = seg_div.bg(focused_seg_bg);
            }

            container = container.child(seg_div);
        }

        container
    }

    fn render_tree_row_content(
        &self,
        index: usize,
        row: &FlatTreeRow,
        cx: &Context<'_, Self>,
    ) -> Div {
        let label_el = if row.is_dir && row.segments.len() > 1 {
            self.render_compact_folder_segments(index, row, cx)
                .into_any_element()
        } else {
            div()
                .text_xs()
                .line_height(rems(1.0))
                .child(row.name.clone())
                .into_any_element()
        };

        div()
            .flex()
            .flex_row()
            .items_center()
            .gap_1p5()
            .overflow_hidden()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .flex_shrink_0()
                    .mt(rems(0.0625))
                    .child(self.tree_icon(row, cx)),
            )
            .child(label_el)
    }

    pub(crate) fn attach_indent_guides<E: ParentElement>(
        mut el: E,
        depth: usize,
        guide_color: gpui_kit::Hsla,
    ) -> E {
        for level in 0..depth {
            el = el.child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(indent_guide_rems(level))
                    .w(px(1.0))
                    .bg(guide_color),
            );
        }
        el
    }

    fn render_explorer_listing_status(
        &self,
        row: &FlatTreeRow,
        cx: &Context<'_, Self>,
    ) -> Option<Div> {
        let tree = self.project_tree.as_ref().filter(|_| row.is_expanded)?;
        let status = tree.listing_error(&row.path).map_or_else(
            || (!tree.has_listing(&row.path)).then(|| "Loading…".to_owned()),
            |error| Some(error.to_string()),
        )?;
        Some(
            div()
                .text_xs()
                .truncate()
                .text_color(cx.theme().muted_foreground)
                .child(status),
        )
    }

    fn render_tree_row(
        &self,
        index: usize,
        row: &FlatTreeRow,
        state: TreeRowState,
        cx: &Context<'_, Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let sidebar_surface = theme.sidebar;
        let selected_surface = theme.sidebar_accent;
        let selected_text = theme.sidebar_accent_foreground;
        let default_text = theme.foreground;
        let focus_ring = theme.primary;
        let drop_bg = theme.primary.opacity(0.22);

        let path = row.path.clone();
        let is_dir = row.is_dir;
        let drag_paths = self.collect_row_drag_paths(&path, state.selected);
        let drag_label = if drag_paths.len() > 1 {
            format!("{} items", drag_paths.len())
        } else {
            row.name.clone()
        };

        let path_for_context = path.clone();
        let path_for_click = path.clone();
        let mut item = div()
            .id(("tree-row", index))
            .h(rems(TREE_ROW_HEIGHT_REMS))
            .flex_shrink_0()
            .relative()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .pl(depth_indent_rems(row.depth))
            .pr_1()
            .py_0p5()
            .rounded_sm()
            .border_1()
            .border_color(if state.focused {
                focus_ring.opacity(0.65)
            } else {
                sidebar_surface
            })
            .cursor_pointer()
            .bg(if state.accent {
                selected_surface
            } else {
                sidebar_surface
            })
            .text_color(if state.accent {
                selected_text
            } else {
                default_text
            })
            .hover(move |s| s.bg(selected_surface))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    this.open_sidebar_context_menu(&path_for_context, event.position, window, cx);
                }),
            )
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                this.handle_sidebar_row_click(&path_for_click, is_dir, event, window, cx);
            }));

        item = Self::attach_indent_guides(item, row.depth, theme.border.opacity(0.65))
            .child(self.render_tree_row_content(index, row, cx))
            .children(self.render_explorer_listing_status(row, cx));

        // Folders receive the drop; files resolve to their parent so sibling drops do not
        // bubble to the tree root handler.
        let drop_dir_move = sidebar_drop_destination(&path, is_dir);
        let drop_dir_import = drop_dir_move.clone();
        item = item
            .drag_over::<DraggedSidebarFiles>(move |style, _, _, _| style.bg(drop_bg))
            .on_drop::<DraggedSidebarFiles>(cx.listener(
                move |this, drag: &DraggedSidebarFiles, window, cx| {
                    cx.stop_propagation();
                    this.move_sidebar_entries_into_dir(
                        drag.paths.clone(),
                        drop_dir_move.clone(),
                        window,
                        cx,
                    );
                },
            ))
            .drag_over::<ExternalPaths>(move |style, _, _, _| style.bg(drop_bg))
            .on_drop::<ExternalPaths>(cx.listener(
                move |this, paths: &ExternalPaths, window, cx| {
                    cx.stop_propagation();
                    this.import_external_paths_into_dir(
                        paths.paths().to_vec(),
                        drop_dir_import.clone(),
                        window,
                        cx,
                    );
                },
            ));

        if !drag_paths.is_empty() {
            let payload = DraggedSidebarFiles {
                paths: drag_paths,
                label: drag_label,
            };
            item = item.on_drag(payload, |drag, _, _, cx| {
                cx.new(|_| DragBadgeView::new(drag.label.clone()))
            });
        }

        item.into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::explorer_row_has_accent;

    #[test]
    fn open_file_and_multi_select_both_get_accent() {
        assert!(explorer_row_has_accent(false, true));
        assert!(explorer_row_has_accent(true, false));
        assert!(explorer_row_has_accent(true, true));
        assert!(!explorer_row_has_accent(false, false));
    }
}
