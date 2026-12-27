//! The Rename Project dialog.

use creso_ui_shared::localized_input::LocalizedPlaceholder as _;
use std::path::{Path, PathBuf};

use creso_projects::ProjectEntry;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Sizable as _};
use gpui_kit::{
    AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, Subscription, Window, div,
    prelude::FluentBuilder as _, px,
};

use super::Renamed;
use crate::home_path::compact_home_path;
use crate::modals::ActiveModal;
use crate::workspace::CresoWorkspace;

/// State of the open dialog.
pub(crate) struct RenameProjectModal {
    root: PathBuf,
    input: Entity<InputState>,
    running: bool,
    error: Option<String>,
    _subscription: Subscription,
}

impl RenameProjectModal {
    /// Whether the folder is being renamed, so the dialog has to stay.
    pub(crate) const fn is_running(&self) -> bool {
        self.running
    }
}

/// The new folder name, when `value` names another folder than `root`.
fn new_folder_name(root: &Path, value: &str) -> Option<String> {
    let name = value.trim();
    let unchanged = root.file_name().is_some_and(|current| current == name);
    (!name.is_empty() && !unchanged).then(|| name.to_owned())
}

/// Asks for a new name of the project `entry`.
pub(crate) fn open_rename_project(
    ws: &mut CresoWorkspace,
    entry: &ProjectEntry,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let folder = entry
        .root_path
        .file_name()
        .map_or_default(|name| name.to_string_lossy().into_owned());
    let input = cx.new(|cx| {
        InputState::new(window, cx).localized_placeholder(
            || tr!("app.project_rename.project_name"),
            window,
            cx,
        )
    });
    input.update(cx, |state, cx| {
        state.set_value(folder.as_str(), window, cx);
        state.set_selected_range(0..folder.len(), cx);
    });
    let subscription = cx.subscribe_in(&input, window, |this, _, event, window, cx| match event {
        InputEvent::PressEnter { .. } => submit_rename_project(this, window, cx),
        InputEvent::Change => {
            if let Some(ActiveModal::RenameProject(modal)) = &mut this.modal.active {
                modal.error = None;
            }
            cx.notify();
        }
        InputEvent::Focus | InputEvent::Blur => {}
    });
    ws.present_modal(
        ActiveModal::RenameProject(Box::new(RenameProjectModal {
            root: entry.root_path.clone(),
            input: input.clone(),
            running: false,
            error: None,
            _subscription: subscription,
        })),
        None,
        window,
        cx,
    );
    input.update(cx, |state, cx| state.focus(window, cx));
}

fn submit_rename_project(
    ws: &mut CresoWorkspace,
    window: &Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let Some(ActiveModal::RenameProject(modal)) = &mut ws.modal.active else {
        return;
    };
    if modal.running {
        return;
    }
    let Some(name) = new_folder_name(&modal.root, &modal.input.read(cx).value()) else {
        return;
    };
    modal.running = true;
    modal.error = None;
    let root = modal.root.clone();
    cx.notify();
    cx.spawn_in(window, async move |this, cx| {
        let result = super::rename(root.clone(), name.clone(), cx).await;
        let _ = this.update_in(cx, |ws, window, cx| {
            finish_rename_project(ws, &root, &name, result, window, cx);
        });
    })
    .detach();
}

fn finish_rename_project(
    ws: &mut CresoWorkspace,
    root: &Path,
    name: &str,
    result: Result<Renamed, String>,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let mut dialog = match &mut ws.modal.active {
        Some(ActiveModal::RenameProject(modal)) if modal.root == root => Some(modal),
        _ => None,
    };
    if let Some(modal) = &mut dialog {
        modal.running = false;
    }
    match (result, dialog) {
        (Err(error), Some(modal)) => {
            modal.error = Some(error);
        }
        (Err(error), None) => ws.set_error(error),
        (Ok(renamed), dialog) => {
            if dialog.is_some() {
                ws.dismiss_modal(window, cx);
            }
            match renamed {
                Renamed::Completely => {
                    ws.set_info(tr!("app.project_rename.renamed_project", name));
                }
                Renamed::DataLeftBehind => {
                    ws.set_error(tr!("app.project_rename.renamed_with_data_left", name));
                }
            }
            CresoWorkspace::refresh_project_existence_async(window, cx);
        }
    }
    cx.notify();
}
pub(crate) fn render_rename_project_card(
    modal: &RenameProjectModal,
    cx: &Context<'_, CresoWorkspace>,
) -> impl IntoElement {
    let theme = cx.theme();
    let name = new_folder_name(&modal.root, &modal.input.read(cx).value());
    div()
        .id("rename-project-card")
        .flex()
        .flex_col()
        .w(px(420.0))
        .gap_3()
        .p_3()
        .rounded_lg()
        .bg(theme.popover)
        .text_color(theme.popover_foreground)
        .border_1()
        .border_color(theme.border)
        .on_click(|_, _, cx| cx.stop_propagation())
        .child(
            div()
                .text_sm()
                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                .child(tr!("app.project_rename.rename_project")),
        )
        .child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(tr!(
                    "app.project_rename.renames_the_folder_on_disk",
                    path = compact_home_path(&modal.root)
                )),
        )
        .child(Input::new(&modal.input).disabled(modal.running))
        .when_some(modal.error.clone(), |card, error| {
            card.child(div().text_xs().text_color(theme.danger).child(error))
        })
        .child(
            div()
                .flex()
                .justify_end()
                .gap_2()
                .child(
                    Button::new("cancel-rename-project")
                        .small()
                        .ghost()
                        .label(tr!("common.cancel"))
                        .disabled(modal.running)
                        .on_click(
                            cx.listener(|this, _, window, cx| this.dismiss_modal(window, cx)),
                        ),
                )
                .child(
                    Button::new("submit-rename-project")
                        .small()
                        .primary()
                        .label(tr!("common.rename"))
                        .loading(modal.running)
                        .disabled(modal.running || name.is_none())
                        .on_click(cx.listener(|this, _, window, cx| {
                            submit_rename_project(this, window, cx);
                        })),
                ),
        )
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::new_folder_name;

    #[test]
    fn only_another_name_can_be_submitted() {
        let root = Path::new("/code/app");
        assert_eq!(new_folder_name(root, " shop "), Some(String::from("shop")));
        assert_eq!(new_folder_name(root, "App"), Some(String::from("App")));
        assert_eq!(new_folder_name(root, "app "), None);
        assert_eq!(new_folder_name(root, "  "), None);
    }
}
