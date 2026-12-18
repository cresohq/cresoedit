//! Settings → Remote → Always-Available Projects section and toggle actions.
//!
//! Lets users pin projects so they remain reachable in Remote Companion even when no desktop
//! CresoEdit window is open for them, via either a native folder dialog or 1-click picks from
//! saved `ProjectStore` entries.
//!
//! Rendering never touches the file system: pinned entries are already canonical, folder
//! existence of pinned projects comes from the [`AgentRegistry`], and saved project folders are
//! checked in the background ([`saved`]).

mod saved;

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use gpui_kit::component::{
    ActiveTheme, Sizable,
    button::Button,
    menu::{DropdownMenu, PopupMenuItem},
};
use gpui_kit::{
    Context, Div, IntoElement, ParentElement, PathPromptOptions, SharedString, Styled, div, px,
};
use tracing::warn;

pub(crate) use self::saved::{
    SavedProjectFolders, refresh_saved_project_folders, saved_projects_section_visible,
};
use super::section::SettingsSection;
use crate::agent_registry::AgentRegistry;
use crate::agent_registry::snapshot::workspace_display_name;
use crate::app_state;
use crate::modals::ActiveModal;
use crate::workspace::CresoWorkspace;

/// Availability status of a pinned remote project shown in Settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PinnedProjectStatus {
    /// Currently open in at least one desktop CresoEdit window.
    WindowOpen,
    /// Reachable in the background via the global [`AgentRegistry`].
    Background,
    /// Pinned directory no longer exists on disk.
    Missing,
}

impl PinnedProjectStatus {
    #[must_use]
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::WindowOpen => "Window open",
            Self::Background => "Background",
            Self::Missing => "Folder missing",
        }
    }
}

/// Classifies a pinned project's current runtime state for display in Settings.
///
/// `path` is a stored pinned entry, which is canonical already, so this never touches the file
/// system (it runs while rendering).
#[must_use]
pub(crate) fn classify_pinned_project(
    path: &Path,
    open_window_paths: &HashSet<PathBuf>,
    exists_on_disk: bool,
) -> PinnedProjectStatus {
    if open_window_paths.contains(path) {
        PinnedProjectStatus::WindowOpen
    } else if exists_on_disk {
        PinnedProjectStatus::Background
    } else {
        PinnedProjectStatus::Missing
    }
}

fn compact_home_path(path: &Path) -> String {
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from)
        && let Ok(rel) = path.strip_prefix(&home)
    {
        return format!("~/{}", rel.display());
    }
    path.display().to_string()
}

impl CresoWorkspace {
    /// Renders the `Always-Available Projects` section inside `Settings → Remote`.
    pub(super) fn render_remote_pinned_projects_section(
        &self,
        query: &str,
        cx: &Context<'_, Self>,
    ) -> Option<Div> {
        let muted = cx.theme().muted_foreground;
        let mut section =
            SettingsSection::new(saved::SECTION_TITLE, query, saved::SECTION_KEYWORDS);
        section.row(saved::ROW_LABEL, saved::ROW_KEYWORDS, |_| {
            self.render_remote_pinned_projects_card(cx)
        });
        section.finish(muted)
    }

    fn render_remote_pinned_projects_card(&self, cx: &Context<'_, Self>) -> Div {
        let theme = cx.theme();
        let muted = theme.muted_foreground;

        let open_paths: HashSet<PathBuf> = cx.try_global::<AgentRegistry>().map_or_default(|reg| {
            reg.workspaces
                .iter()
                .filter(|(_, rt)| rt.is_window_open())
                .map(|(path, _)| path.clone())
                .collect()
        });

        let mut container = div()
            .flex()
            .flex_col()
            .gap_1p5()
            .child(
                div()
                    .text_xs()
                    .text_color(muted)
                    .child("Reach these projects from paired devices even without an open window."),
            )
            .child(self.render_remote_pinned_projects_actions(cx));

        if self.config.remote.pinned_projects.is_empty() {
            return container.child(
                div()
                    .px_2p5()
                    .py_2()
                    .rounded_md()
                    .bg(theme.sidebar)
                    .text_xs()
                    .text_color(muted)
                    .child(
                        "No pinned remote projects yet. Open windows are always reachable automatically.",
                    ),
            );
        }

        for (idx, path) in self.config.remote.pinned_projects.iter().enumerate() {
            container = container.child(Self::render_remote_pinned_project_row(
                idx,
                path,
                &open_paths,
                cx,
            ));
        }

        container
    }

    fn render_remote_pinned_projects_actions(&self, cx: &Context<'_, Self>) -> Div {
        let existing = match &self.modal.active {
            Some(ActiveModal::Settings(settings)) => Some(settings.remote_saved_folders.existing()),
            _ => None,
        };
        let unpinned_saved = existing.map_or_default(|existing| {
            saved::unpinned_saved_projects(
                app_state::project_store(cx).filter_projects(""),
                existing,
                &self.config.remote,
            )
        });

        let workspace = cx.weak_entity();
        let mut actions = div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_end()
            .gap_1p5();
        if !unpinned_saved.is_empty() {
            actions = actions.child(
                Button::new("settings-remote-add-saved-project")
                    .small()
                    .label("Add Saved Project ▾")
                    .dropdown_menu(move |mut menu, _, _| {
                        for (name, path) in &unpinned_saved {
                            let ws = workspace.clone();
                            let target = path.clone();
                            menu = menu.item(PopupMenuItem::new(name.clone()).on_click(
                                move |_, _, cx| {
                                    let _ = ws.update(cx, |this, cx| {
                                        this.add_remote_pinned_project(&target, cx);
                                    });
                                },
                            ));
                        }
                        menu
                    })
                    .into_any_element(),
            );
        }
        actions.child(
            Button::new("settings-remote-add-folder")
                .small()
                .label("Add Folder…")
                .on_click(cx.listener(|_, _, _, cx| {
                    Self::prompt_add_remote_pinned_project(cx);
                })),
        )
    }

    fn render_remote_pinned_project_row(
        idx: usize,
        path: &Path,
        open_paths: &HashSet<PathBuf>,
        cx: &Context<'_, Self>,
    ) -> Div {
        let theme = cx.theme();
        let fg = theme.foreground;
        let muted = theme.muted_foreground;
        let name = workspace_display_name(path);
        let display_path = compact_home_path(path);
        // Registry keys and pinned entries are both canonical: look up directly, since
        // `AgentRegistry::workspace` would canonicalize (a file system call) while rendering.
        let exists = open_paths.contains(path)
            || cx
                .try_global::<AgentRegistry>()
                .and_then(|reg| reg.workspaces.get(path))
                .is_none_or(|rt| rt.root_dir_exists);
        let status = classify_pinned_project(path, open_paths, exists);
        let (dot_color, status_color) = match status {
            PinnedProjectStatus::WindowOpen => (theme.success, theme.success),
            PinnedProjectStatus::Background => (theme.primary, theme.primary),
            PinnedProjectStatus::Missing => (theme.danger, theme.danger),
        };
        let remove_path = path.to_path_buf();

        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap_2()
            .px_2p5()
            .py_1p5()
            .rounded_md()
            .bg(theme.sidebar)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w(px(0.0))
                    .gap_0p5()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_1p5()
                            .child(
                                div()
                                    .w(px(7.0))
                                    .h(px(7.0))
                                    .rounded_full()
                                    .flex_shrink_0()
                                    .bg(dot_color),
                            )
                            .child(div().text_xs().text_color(fg).child(name))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(status_color)
                                    .child(format!("· {}", status.label())),
                            ),
                    )
                    .child(div().text_xs().text_color(muted).child(display_path)),
            )
            .child(
                Button::new(("settings-remote-remove-project", idx))
                    .small()
                    .label("Remove")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.remove_remote_pinned_project(&remove_path, cx);
                    })),
            )
    }

    /// Toggles `path` in `config.remote.pinned_projects` (used by the Projects sidebar button).
    pub(crate) fn toggle_remote_pinned_project(&mut self, path: &Path, cx: &mut Context<'_, Self>) {
        if self.config.remote.is_project_pinned(path) {
            self.remove_remote_pinned_project(path, cx);
        } else {
            self.add_remote_pinned_project(path, cx);
        }
    }

    /// Pins `path` as always-available in Remote Companion and saves `config.toml`.
    pub(crate) fn add_remote_pinned_project(&mut self, path: &Path, cx: &mut Context<'_, Self>) {
        let name = workspace_display_name(path);
        if self.config.remote.add_pinned_project(path) {
            self.persist_config_async(cx);
            self.set_info(format!(
                "Pinned “{name}” for always-available Remote Companion access."
            ));
            cx.notify();
        }
    }

    /// Removes `path` from always-available Remote Companion projects and saves `config.toml`.
    pub(crate) fn remove_remote_pinned_project(&mut self, path: &Path, cx: &mut Context<'_, Self>) {
        let name = workspace_display_name(path);
        if self.config.remote.remove_pinned_project(path) {
            self.persist_config_async(cx);
            self.set_info(format!("Removed “{name}” from pinned Remote projects."));
            cx.notify();
        }
    }

    /// Opens the native folder dialog to pin any directory for Remote Companion access.
    pub(crate) fn prompt_add_remote_pinned_project(cx: &Context<'_, Self>) {
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(SharedString::from(
                "Select project folder for always-available Remote access",
            )),
        });

        cx.spawn(async move |weak, cx| {
            let selected = match receiver.await {
                Ok(Ok(Some(paths))) => paths.into_iter().next(),
                Ok(Ok(None)) | Err(_) => return,
                Ok(Err(err)) => {
                    warn!(
                        ?err,
                        "Native folder dialog for Remote pinned project failed"
                    );
                    return;
                }
            };
            if let Some(folder) = selected {
                let _ = weak.update(cx, |this, cx| {
                    this.add_remote_pinned_project(&folder, cx);
                });
            }
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::path::PathBuf;

    use super::{PinnedProjectStatus, classify_pinned_project};

    #[test]
    fn classifies_open_background_and_missing_pinned_projects() {
        let open_path = PathBuf::from("/nonexistent/open-proj");
        let bg_path = PathBuf::from("/nonexistent/bg-proj");
        let missing_path = PathBuf::from("/nonexistent/missing-proj");

        let mut open_set = HashSet::new();
        open_set.insert(open_path.clone());

        assert_eq!(
            classify_pinned_project(&open_path, &open_set, true),
            PinnedProjectStatus::WindowOpen
        );
        assert_eq!(
            classify_pinned_project(&bg_path, &open_set, true),
            PinnedProjectStatus::Background
        );
        assert_eq!(
            classify_pinned_project(&missing_path, &open_set, false),
            PinnedProjectStatus::Missing
        );
    }
}
