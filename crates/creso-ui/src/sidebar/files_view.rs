//! The Explorer (the sidebar's Files tab) as a view that never reads the workspace.
//!
//! It renders from the [`ExplorerModel`] the workspace pushes after each notification, and its
//! handlers call the workspace through a weak handle. A workspace notification that changes
//! nothing the Explorer shows leaves it as it was drawn.

use creso_projects::FlatTreeRow;
use gpui_kit::assets::IconName as LucideIcon;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Paste, Redo, Undo};
use gpui_kit::component::{ActiveTheme, Icon, Selectable, Sizable};
use gpui_kit::{
    AnyElement, App, AppContext as _, ClickEvent, Context, Div, ExternalPaths, InteractiveElement,
    IntoElement, MouseButton, MouseDownEvent, ParentElement, Render, StatefulInteractiveElement,
    Styled, WeakEntity, Window, div, px, rems, uniform_list,
};

use super::depth_indent_rems;
mod prompt_rows;

use prompt_rows::icon_slot;

use super::drag_stack_view::{DragStart, SidebarDragStackView};
use super::explorer_model::{ExplorerModel, TreeRowState};
use super::indent::TREE_ROW_HEIGHT_REMS;
use crate::actions::{SIDEBAR_TREE_CONTEXT, SidebarPasteFiles};
use crate::split_view::DraggedSidebarFiles;
use crate::workspace::sidebar::sidebar_drop_destination;
use crate::workspace::{CresoWorkspace, ExplorerPromptKind};

pub(crate) struct FilesView {
    workspace: WeakEntity<CresoWorkspace>,
    /// This view, read when a drag starts to build its card stack.
    this: WeakEntity<Self>,
    model: Option<ExplorerModel>,
}

impl FilesView {
    pub(crate) const fn new(workspace: WeakEntity<CresoWorkspace>, this: WeakEntity<Self>) -> Self {
        Self {
            workspace,
            this,
            model: None,
        }
    }

    /// Takes the model the workspace pushes, redrawing only when it changed.
    pub(crate) fn set_model(&mut self, model: ExplorerModel, cx: &mut Context<'_, Self>) {
        if self.model.as_ref() != Some(&model) {
            self.model = Some(model);
            cx.notify();
        }
    }

    fn listener<E: ?Sized>(
        &self,
        handler: impl Fn(&mut CresoWorkspace, &E, &mut Window, &mut Context<'_, CresoWorkspace>)
        + 'static,
    ) -> impl Fn(&E, &mut Window, &mut App) + 'static {
        let workspace = self.workspace.clone();
        move |event, window, cx| {
            let _ = workspace.update(cx, |ws, cx| handler(ws, event, window, cx));
        }
    }
}

impl Render for FilesView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        render_span!("FilesView");
        // The cached body slot does not stretch its content: fill it.
        let body = div().flex().flex_col().gap_2().size_full();
        let Some(model) = self.model.as_ref() else {
            return body;
        };
        let body = if model.project.is_some() {
            body.child(self.render_toolbar(model))
        } else {
            body.child(self.render_no_project_actions(cx))
        };
        body.children(self.render_delete_confirm_bar(model, cx))
            .child(self.render_file_tree_section(model, window, cx))
    }
}

impl FilesView {
    fn render_no_project_actions(&self, cx: &App) -> Div {
        let theme = cx.theme();
        let button_surface = theme.secondary;
        let button_hover = theme.secondary_hover;
        let button_text = theme.secondary_foreground;
        let button = |id: &'static str| {
            div()
                .id(id)
                .px_2()
                .py_1()
                .rounded_md()
                .bg(button_surface)
                .text_xs()
                .text_color(button_text)
                .cursor_pointer()
                .hover(move |s| s.bg(button_hover))
        };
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
                        button("sidebar-open-folder-btn")
                            .flex_1()
                            .flex()
                            .items_center()
                            .justify_center()
                            .on_click(self.listener(|_, _, window, cx| {
                                CresoWorkspace::open_folder_dialog(window, cx);
                            }))
                            .child(tr!("explorer.files_view.open_folder")),
                    )
                    .child(
                        button("sidebar-demo-btn")
                            .on_click(self.listener(|ws, _, window, cx| {
                                ws.open_demo_tabs(window, cx);
                            }))
                            .child(tr!("explorer.files_view.demo")),
                    ),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(tr!("explorer.files_view.drag_a_folder_into_the_window")),
            )
    }

    fn render_toolbar(&self, model: &ExplorerModel) -> Div {
        let showing_ignored = model.show_ignored;
        let tool = |id: &'static str, icon: LucideIcon, tooltip: &'static str| {
            Button::new(id)
                .icon(Icon::new(icon))
                .tooltip(tooltip)
                .ghost()
                .xsmall()
        };
        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_end()
            .flex_shrink_0()
            .gap_0p5()
            .child(
                tool(
                    "explorer-new-file",
                    LucideIcon::FilePlus,
                    tr!("explorer.shared.new_file"),
                )
                .on_click(self.listener(|ws, _, window, cx| {
                    ws.begin_explorer_prompt(ExplorerPromptKind::NewFile, window, cx);
                })),
            )
            .child(
                tool(
                    "explorer-new-dir",
                    LucideIcon::FolderPlus,
                    tr!("explorer.shared.new_folder"),
                )
                .on_click(self.listener(|ws, _, window, cx| {
                    ws.begin_explorer_prompt(ExplorerPromptKind::NewDirectory, window, cx);
                })),
            )
            .child(
                tool(
                    "explorer-collapse-all",
                    LucideIcon::ListCollapse,
                    tr!("explorer.files_view.collapse_all_folders"),
                )
                .on_click(self.listener(|ws, _, window, cx| {
                    ws.collapse_all_explorer_folders(window, cx);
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
                        tr!("explorer.files_view.ignored_files_are_visible_click_to")
                    } else {
                        tr!("explorer.files_view.ignored_files_are_hidden_click_to")
                    })
                    .ghost()
                    .xsmall()
                    .selected(showing_ignored)
                    .on_click(self.listener(|ws, _, _, cx| ws.toggle_explorer_gitignore(cx))),
            )
    }

    fn render_delete_confirm_bar(&self, model: &ExplorerModel, cx: &App) -> Option<Div> {
        let prompt_label = model.delete_prompt()?;
        let theme = cx.theme();
        Some(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .p_2()
                .rounded_md()
                .bg(theme.secondary)
                .border_1()
                .border_color(theme.danger)
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.foreground)
                        .child(prompt_label),
                )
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
                                .bg(theme.danger)
                                .text_xs()
                                .text_color(theme.danger_foreground)
                                .cursor_pointer()
                                .on_click(self.listener(|ws, _, window, cx| {
                                    ws.confirm_delete_entries(window, cx);
                                }))
                                .child(tr!("common.delete")),
                        )
                        .child(
                            div()
                                .id("cancel-delete-entry")
                                .px_2()
                                .py_0p5()
                                .rounded_sm()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .cursor_pointer()
                                .on_click(self.listener(|ws, _, _, cx| {
                                    ws.modal.pending_delete.clear();
                                    cx.notify();
                                }))
                                .child(tr!("common.cancel")),
                        ),
                ),
        )
    }

    fn render_file_tree_section(
        &self,
        model: &ExplorerModel,
        window: &Window,
        cx: &Context<'_, Self>,
    ) -> Div {
        render_span!("render_file_tree_section");
        let Some(project) = &model.project else {
            return div().flex_1();
        };
        let theme = cx.theme();
        let root_drop_move = project.root.clone();
        let root_drop_import = project.root.clone();
        let drop_bg = theme.primary.opacity(0.28);
        let mut inner = div()
            .id("file-tree-scroll-inner")
            .track_focus(&model.focus_handle)
            .key_context(SIDEBAR_TREE_CONTEXT)
            .on_action(self.listener(|ws, action: &Undo, window, cx| {
                ws.on_sidebar_undo(action, window, cx);
            }))
            .on_action(self.listener(|ws, action: &Redo, window, cx| {
                ws.on_sidebar_redo(action, window, cx);
            }))
            .on_action(self.listener(|ws, _: &Paste, window, cx| {
                if ws.explorer.focus_handle.is_focused(window) {
                    ws.on_sidebar_paste(&SidebarPasteFiles, window, cx);
                } else {
                    cx.propagate();
                }
            }))
            .flex()
            .flex_col()
            .size_full()
            .min_h(px(0.0))
            .overflow_hidden()
            .on_drop::<DraggedSidebarFiles>(self.listener(
                move |ws, drag: &DraggedSidebarFiles, window, cx| {
                    ws.move_sidebar_entries_into_dir(
                        drag.paths.to_vec(),
                        root_drop_move.clone(),
                        window,
                        cx,
                    );
                },
            ))
            .drag_over::<ExternalPaths>(move |style, _, _, _| style.bg(drop_bg))
            .on_drop::<ExternalPaths>(self.listener(
                move |ws, paths: &ExternalPaths, window, cx| {
                    cx.stop_propagation();
                    ws.import_external_paths_into_dir(
                        paths.paths().to_vec(),
                        root_drop_import.clone(),
                        window,
                        cx,
                    );
                },
            ));

        let row_count = model.rows().len();
        if let Some(prompt_list) = self.render_inline_prompt_list(model, window, cx) {
            inner = inner.child(prompt_list);
        } else if row_count == 0 {
            let message = project
                .listing
                .root_error
                .clone()
                .unwrap_or_else(|| tr!("explorer.files_view.folder_is_empty").to_owned());
            inner = inner.child(
                div()
                    .px_2()
                    .py_1()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(message),
            );
        } else {
            inner = inner.child(
                uniform_list(
                    "file-tree-rows",
                    row_count,
                    cx.processor(|view, range: std::ops::Range<usize>, _, cx| {
                        let Some(model) = view.model.as_ref() else {
                            return Vec::new();
                        };
                        range
                            .filter_map(|index| {
                                let row = model.rows().get(index)?;
                                Some(view.render_tree_row(
                                    model,
                                    index,
                                    row,
                                    model.row_state(row),
                                    cx,
                                ))
                            })
                            .collect()
                    }),
                )
                .size_full()
                .min_h(px(0.0))
                .track_scroll(&model.scroll),
            );
        }

        div().flex_1().min_h(px(0.0)).w_full().child(inner)
    }

    fn render_compact_folder_segments(
        &self,
        model: &ExplorerModel,
        row_index: usize,
        row: &FlatTreeRow,
        cx: &App,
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
            let is_focused_seg = model.focused.as_deref() == Some(segment.path.as_path());
            let seg_id = (row_index << 8) ^ seg_idx;

            let mut seg_div = div()
                .id(("tree-seg", seg_id))
                .px_0p5()
                .rounded_sm()
                .text_xs()
                .line_height(rems(1.0))
                .hover(move |s| s.bg(segment_hover))
                .drag_over::<DraggedSidebarFiles>(move |style, _, _, _| style.bg(drop_bg))
                .on_drop::<DraggedSidebarFiles>(self.listener(
                    move |ws, drag: &DraggedSidebarFiles, window, cx| {
                        cx.stop_propagation();
                        ws.move_sidebar_entries_into_dir(
                            drag.paths.to_vec(),
                            seg_path_drop.clone(),
                            window,
                            cx,
                        );
                    },
                ))
                .drag_over::<ExternalPaths>(move |style, _, _, _| style.bg(drop_bg))
                .on_drop::<ExternalPaths>(self.listener(
                    move |ws, paths: &ExternalPaths, window, cx| {
                        cx.stop_propagation();
                        ws.import_external_paths_into_dir(
                            paths.paths().to_vec(),
                            seg_path_import.clone(),
                            window,
                            cx,
                        );
                    },
                ))
                .on_mouse_down(
                    MouseButton::Right,
                    self.listener(move |ws, event: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        ws.open_sidebar_context_menu(&seg_path_ctx, event.position, window, cx);
                    }),
                )
                .on_click(self.listener(move |ws, event: &ClickEvent, window, cx| {
                    cx.stop_propagation();
                    ws.handle_sidebar_compact_segment_click(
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
        model: &ExplorerModel,
        index: usize,
        row: &FlatTreeRow,
        cx: &App,
    ) -> Div {
        let label_el = if row.is_dir && row.segments.len() > 1 {
            self.render_compact_folder_segments(model, index, row, cx)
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
            .child(icon_slot(model.icons.tree(row, cx)))
            .child(label_el)
    }

    fn render_tree_row(
        &self,
        model: &ExplorerModel,
        index: usize,
        row: &FlatTreeRow,
        state: TreeRowState,
        cx: &App,
    ) -> AnyElement {
        let theme = cx.theme();
        let sidebar_surface = theme.sidebar;
        let selected_surface = theme.sidebar_accent;
        let drop_bg = theme.primary.opacity(0.22);

        let path = row.path.clone();
        let is_dir = row.is_dir;
        let drag_paths = model.drag_paths(&path, state.selected);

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
                theme.primary.opacity(0.65)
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
                theme.sidebar_accent_foreground
            } else {
                theme.foreground
            })
            .hover(move |s| s.bg(selected_surface))
            .on_mouse_down(
                MouseButton::Right,
                self.listener(move |ws, event: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    ws.open_sidebar_context_menu(&path_for_context, event.position, window, cx);
                }),
            )
            .on_click(self.listener(move |ws, event: &ClickEvent, window, cx| {
                ws.handle_sidebar_row_click(&path_for_click, is_dir, event, window, cx);
            }));

        item = CresoWorkspace::attach_indent_guides(item, row.depth, theme.border.opacity(0.65))
            .child(self.render_tree_row_content(model, index, row, cx))
            .children(model.status(index).map(|status| {
                div()
                    .text_xs()
                    .truncate()
                    .text_color(theme.muted_foreground)
                    .child(status.to_owned())
            }));

        item = self.attach_row_drops(item, &path, is_dir, drop_bg);

        if !drag_paths.is_empty() {
            let payload = DraggedSidebarFiles { paths: drag_paths };
            let this = self.this.clone();
            item = item.on_drag(payload, move |drag, cursor_offset, window, cx| {
                let start = DragStart {
                    paths: &drag.paths,
                    grabbed: &path,
                    grabbed_row: index,
                    cursor_offset,
                };
                let stack = this
                    .upgrade()
                    .and_then(|view| {
                        view.read(cx)
                            .model
                            .as_ref()
                            .map(|model| SidebarDragStackView::new(model, &start, window))
                    })
                    .unwrap_or_else(|| SidebarDragStackView::without_model(&start));
                cx.new(|_| stack)
            });
        }

        item.into_any_element()
    }

    /// Drops on a row: folders receive them; files resolve to their parent so sibling drops do
    /// not bubble to the tree root handler.
    fn attach_row_drops(
        &self,
        item: gpui_kit::Stateful<Div>,
        path: &std::path::Path,
        is_dir: bool,
        drop_bg: gpui_kit::Hsla,
    ) -> gpui_kit::Stateful<Div> {
        let drop_dir_move = sidebar_drop_destination(path, is_dir);
        let drop_dir_import = drop_dir_move.clone();
        item.drag_over::<DraggedSidebarFiles>(move |style, _, _, _| style.bg(drop_bg))
            .on_drop::<DraggedSidebarFiles>(self.listener(
                move |ws, drag: &DraggedSidebarFiles, window, cx| {
                    cx.stop_propagation();
                    ws.move_sidebar_entries_into_dir(
                        drag.paths.to_vec(),
                        drop_dir_move.clone(),
                        window,
                        cx,
                    );
                },
            ))
            .drag_over::<ExternalPaths>(move |style, _, _, _| style.bg(drop_bg))
            .on_drop::<ExternalPaths>(self.listener(
                move |ws, paths: &ExternalPaths, window, cx| {
                    cx.stop_propagation();
                    ws.import_external_paths_into_dir(
                        paths.paths().to_vec(),
                        drop_dir_import.clone(),
                        window,
                        cx,
                    );
                },
            ))
    }
}
