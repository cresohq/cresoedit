//! Sidebar panel for managing and switching saved project folders (`Cmd+Shift+P`).

use std::path::{Path, PathBuf};

use creso_kit::assets::IconName as LucideIcon;
use creso_kit::component::button::{Button, ButtonVariants};
use creso_kit::component::input::Input;
use creso_kit::component::{ActiveTheme, Icon, Sizable};
use creso_kit::{
    Context, Div, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement,
    Styled, Window, div, prelude::FluentBuilder as _, px,
};
use creso_projects::ProjectEntry;

use crate::app_state;
use crate::git_panel::SidebarTab;
use crate::home_path::compact_home_path;
use crate::workspace::CresoWorkspace;

impl CresoWorkspace {
    /// Probes saved project folders on the background executor so rendering never calls `stat`.
    pub(crate) fn refresh_project_existence_async(window: &Window, cx: &Context<'_, Self>) {
        let paths: Vec<PathBuf> = app_state::project_store(cx)
            .filter_projects("")
            .into_iter()
            .map(|entry| entry.root_path.clone())
            .collect();
        cx.spawn_in(window, async move |this, cx| {
            let results: std::collections::HashMap<PathBuf, bool> = cx
                .background_executor()
                .spawn(
                    #[expect(
                        clippy::disallowed_methods,
                        reason = "runs on the background executor"
                    )]
                    async move {
                        // Remote projects count as present; their host is asked only once
                        // connected.
                        paths
                            .into_iter()
                            .map(|path| {
                                let exists = creso_ssh::is_remote(&path) || path.is_dir();
                                (path, exists)
                            })
                            .collect()
                    },
                )
                .await;
            let _ = this.update(cx, |ws, cx| {
                if ws.search.project_exists != results {
                    ws.search.project_exists = results;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(crate) fn render_projects_panel(&self, cx: &Context<'_, Self>) -> Div {
        let theme = cx.theme();
        let muted_color = theme.muted_foreground;

        let query = self
            .search
            .project_filter_input
            .read(cx)
            .value()
            .to_string();
        let entries = app_state::project_store(cx).filter_projects(&query);
        let active_root = self.explorer.tree.as_ref().map(|idx| idx.root_path.clone());

        let mut list = div()
            .id("sidebar-projects-scroll")
            .flex()
            .flex_col()
            .size_full()
            .overflow_y_scroll()
            .gap_1();

        let mut folded = false;
        if let Some((heading, closed)) =
            crate::computers_panel::local_heading(entries.len(), &query, cx)
        {
            folded = closed;
            list = list.child(heading);
        }
        let (remote, found) =
            crate::computers_panel::render_computers(&query, self.explorer.away.as_deref(), cx);
        if entries.is_empty() && !folded && !found {
            list = list.child(div().px_1().py_2().text_xs().text_color(muted_color).child(
                if query.trim().is_empty() {
                    tr!("app.projects_panel.no_saved_projects_yet_add_a")
                } else {
                    tr!("app.projects_panel.no_matching_projects")
                },
            ));
        } else if !folded {
            for (idx, entry) in entries.into_iter().enumerate() {
                let is_active = active_root
                    .as_deref()
                    .is_some_and(|root| root == entry.root_path);
                list = list.child(self.render_sidebar_project_row(idx, entry, is_active, cx));
            }
        }
        list = list.child(remote);

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.0))
            .gap_2()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(div().text_xs().text_color(muted_color).child(
                        crate::actions::shortcut_text(tr_template!("app.projects_panel.projects")),
                    ))
                    .child(
                        Button::new("sidebar-pm-add-folder")
                            .icon(Icon::new(LucideIcon::FolderPlus))
                            .tooltip(crate::actions::shortcut_text(tr_template!(
                                "app.projects_panel.open_project_folder"
                            )))
                            .ghost()
                            .xsmall()
                            .on_click(cx.listener(|_this, _, window, cx| {
                                Self::open_folder_dialog(window, cx);
                            })),
                    ),
            )
            .child(Input::new(&self.search.project_filter_input))
            .child(div().flex_1().min_h(px(0.0)).w_full().child(list))
            .child(
                div()
                    .text_xs()
                    .text_color(muted_color)
                    .child(crate::actions::shortcut_text(tr_template!(
                        "app.projects_panel.click_new_window_pin_remove"
                    ))),
            )
    }

    fn render_sidebar_project_actions(
        index: usize,
        entry: &ProjectEntry,
        exists: bool,
        remote_pinned: bool,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        let root_path: &Path = &entry.root_path;
        let pinned = entry.pinned;
        // Folders on an SSH host are renamed there.
        let renamable = (exists && !entry.is_remote()).then(|| entry.clone());
        let theme = cx.theme();
        let muted_text = theme.muted_foreground;
        let primary_text = theme.foreground;
        let remote_active_color = theme.primary;
        let star_color = theme.warning;
        let danger_color = theme.danger;
        let path_new_window = root_path.to_path_buf();
        let path_remote = root_path.to_path_buf();
        let path_pin = root_path.to_path_buf();
        let path_remove = root_path.to_path_buf();

        div()
            .flex()
            .flex_row()
            .items_center()
            .flex_shrink_0()
            .gap_0p5()
            .child(
                Button::new(("sidebar-pm-remote", index))
                    .xsmall()
                    .ghost()
                    .icon(Icon::new(LucideIcon::Globe).xsmall())
                    .text_color(if remote_pinned {
                        remote_active_color
                    } else {
                        muted_text
                    })
                    .tooltip(if remote_pinned {
                        tr!("app.projects_panel.always_available_via_remote_companion")
                    } else {
                        tr!("app.projects_panel.keep_available_via_remote_companion")
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.toggle_remote_pinned_project(&path_remote, cx);
                    })),
            )
            .when_some(renamable, |row, entry| {
                row.child(Self::render_local_project_buttons(
                    index, entry, muted_text, cx,
                ))
            })
            .child(
                div()
                    .id(("sidebar-pm-new-window", index))
                    .px_1()
                    .py_0p5()
                    .rounded_sm()
                    .text_xs()
                    .text_color(muted_text)
                    .hover(move |s| s.text_color(primary_text))
                    .on_click(cx.listener(move |_this, _, _, cx| {
                        cx.stop_propagation();
                        app_state::open_project_in_new_window(path_new_window.clone(), cx);
                    }))
                    .child("↗"),
            )
            .child(
                div()
                    .id(("sidebar-pm-pin", index))
                    .px_1()
                    .py_0p5()
                    .rounded_sm()
                    .text_xs()
                    .text_color(if pinned { star_color } else { muted_text })
                    .on_click(cx.listener(move |_this, _, _, cx| {
                        cx.stop_propagation();
                        Self::toggle_project_pin(&path_pin, cx);
                    }))
                    .child(if pinned { "★" } else { "☆" }),
            )
            .child(
                div()
                    .id(("sidebar-pm-remove", index))
                    .px_1()
                    .py_0p5()
                    .rounded_sm()
                    .text_xs()
                    .text_color(muted_text)
                    .hover(move |s| s.text_color(danger_color))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.remove_saved_project(&path_remove, cx);
                    }))
                    .child("×"),
            )
    }

    fn render_local_project_buttons(
        index: usize,
        entry: ProjectEntry,
        muted_text: creso_kit::Hsla,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        let entry_import = entry.clone();
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap_0p5()
            .child(
                Button::new(("sidebar-pm-import", index))
                    .xsmall()
                    .ghost()
                    .icon(Icon::new(LucideIcon::Inbox).xsmall())
                    .text_color(muted_text)
                    .tooltip(tr!("app.projects_panel.import_chats"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        crate::import_chats::open_import_chats_dialog(
                            this,
                            &entry_import,
                            window,
                            cx,
                        );
                    })),
            )
            .child(
                Button::new(("sidebar-pm-rename", index))
                    .xsmall()
                    .ghost()
                    .icon(Icon::new(LucideIcon::Pencil).xsmall())
                    .text_color(muted_text)
                    .tooltip(tr!("app.projects_panel.rename_project_and_folder"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        crate::project_rename::open_rename_project(this, &entry, window, cx);
                    })),
            )
    }

    fn render_sidebar_project_row(
        &self,
        index: usize,
        entry: &ProjectEntry,
        is_active: bool,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let hover_surface = theme.sidebar_accent;
        let active_surface = theme.secondary;
        let default_surface = theme.sidebar;
        let primary_text = theme.foreground;
        let muted_text = theme.muted_foreground;
        let active_dot = theme.success;
        let danger_color = theme.danger;
        let remote_pinned = self.config.remote.is_project_pinned(&entry.root_path);

        let path_open: PathBuf = entry.root_path.clone();
        let exists = self
            .search
            .project_exists
            .get(&entry.root_path)
            .copied()
            .unwrap_or(true);
        let subtitle = if exists {
            compact_home_path(&entry.root_path)
        } else {
            tr!(
                "app.projects_panel.missing",
                root_path = compact_home_path(&entry.root_path)
            )
        };

        div()
            .id(("sidebar-pm-row", index))
            .debug_selector(|| format!("sidebar-pm-row-{index}"))
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap_1()
            .px_2()
            .py_1p5()
            .rounded_md()
            .cursor_pointer()
            .bg(if is_active {
                active_surface
            } else {
                default_surface
            })
            .hover(move |s| s.bg(hover_surface))
            .on_click(
                cx.listener(move |this, event: &creso_kit::ClickEvent, window, cx| {
                    if crate::actions::is_command_click(event.modifiers()) {
                        app_state::open_project_in_new_window(path_open.clone(), cx);
                    } else {
                        this.sidebar_tab = SidebarTab::Files;
                        this.open_project_async(&path_open, window, cx);
                    }
                }),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w(px(0.0))
                    .gap_0p5()
                    .overflow_hidden()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_1p5()
                            .overflow_hidden()
                            .when(is_active, |row| {
                                row.child(div().text_xs().text_color(active_dot).child("●"))
                            })
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(primary_text)
                                    .overflow_hidden()
                                    .child(entry.name.clone()),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(if exists { muted_text } else { danger_color })
                            .overflow_hidden()
                            .child(subtitle),
                    ),
            )
            .child(Self::render_sidebar_project_actions(
                index,
                entry,
                exists,
                remote_pinned,
                cx,
            ))
    }
}
