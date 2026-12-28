//! Settings → Tasks: the current project's saved tasks and its tasks file.

use creso_kit::component::button::{Button, ButtonVariants as _};
use creso_kit::component::{ActiveTheme, Sizable};
use creso_kit::{Context, Div, ParentElement, Styled, div};
use creso_projects::tasks::tasks_file_path;

use super::controls::button_group;
use super::section::{SettingsSection, settings_page};
use crate::actions::{SHORTCUT_SPECS, format_shortcut_display, primary_key};
use crate::tasks::{ProjectTasks, TasksLoad};
use crate::workspace::CresoWorkspace;

/// Settings → Tasks page (a free function so `CresoWorkspace` gains no `impl` file).
pub(super) fn render_settings_tasks(
    ws: &CresoWorkspace,
    query: &str,
    cx: &Context<'_, CresoWorkspace>,
) -> Option<Div> {
    let muted = cx.theme().muted_foreground;
    let state = ws.modal.tasks.read(cx);
    let mut file = SettingsSection::new(
        tr_key!("settings.tasks.tasks_file"),
        query,
        &["tasks", "run task", "commands", "tasks.toml"],
    );
    let Some(root) = ws.explorer.tree.as_ref().map(|tree| tree.root_path.clone()) else {
        file.row(
            tr_key!("settings.tasks.project_tasks"),
            &["tasks"],
            |label| {
                ws.render_setting_row(
                    label,
                    tr!("settings.tasks.open_a_project_folder_to_save"),
                    div(),
                    cx,
                )
            },
        );
        return settings_page([file.finish(muted)]);
    };
    let path = tasks_file_path(&root).display().to_string();
    file.row(
        tr_key!("settings.tasks.tasks_file"),
        &["open", "copy", "path"],
        |label| {
            ws.render_setting_row(
                label,
                tr!("settings.tasks.copy_the_path_to_reuse_the", path),
                button_group()
                    .child(
                        Button::new("settings-tasks-open")
                            .small()
                            .label(tr!("settings.tasks.open"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.dismiss_modal(window, cx);
                                crate::tasks::open_tasks_file(this, window, cx);
                            })),
                    )
                    .child(
                        Button::new("settings-tasks-copy")
                            .small()
                            .ghost()
                            .label(tr!("settings.tasks.copy_path"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                crate::tasks::copy_tasks_file_path(this, cx);
                            })),
                    ),
                cx,
            )
        },
    );

    let mut list = SettingsSection::new(
        tr_key!("settings.tasks.project_tasks"),
        query,
        &["tasks", "run task"],
    );
    let loaded_here = ws.modal.tasks.read(cx).root() == Some(root.as_path());
    let summary = tasks_summary(state, loaded_here, &run_task_shortcut(ws));
    list.row(
        tr_key!("settings.tasks.manage_tasks"),
        &["add", "edit", "rename", "delete"],
        |label| {
            ws.render_setting_row(
                label,
                summary,
                Button::new("settings-tasks-edit")
                    .small()
                    .primary()
                    .label(tr!("settings.tasks.edit_tasks"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        crate::tasks::open_run_task_picker(this, window, cx);
                    })),
                cx,
            )
        },
    );
    for task in state.tasks().iter().filter(|_| loaded_here) {
        if settings_query_matches_task(list.query(), &task.name, &task.command) {
            list.child(
                div()
                    .flex()
                    .flex_col()
                    .px_2p5()
                    .py_1()
                    .child(div().text_xs().child(task.name.clone()))
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .truncate()
                            .child(task.command.clone()),
                    ),
            );
        }
    }
    settings_page([file.finish(muted), list.finish(muted)])
}

fn settings_query_matches_task(query: &str, name: &str, command: &str) -> bool {
    query.is_empty()
        || name.to_lowercase().contains(query)
        || command.to_lowercase().contains(query)
}

/// Display text of the (possibly rebound) Run Task shortcut.
fn run_task_shortcut(ws: &CresoWorkspace) -> String {
    SHORTCUT_SPECS
        .iter()
        .find(|spec| spec.id == "run_task")
        .map_or_else(String::new, |spec| {
            format_shortcut_display(&primary_key(spec, &ws.config.keybindings))
        })
}

fn tasks_summary(state: &ProjectTasks, loaded_here: bool, shortcut: &str) -> String {
    match state.load_state() {
        _ if !loaded_here => tr!("settings.tasks.shown_after_opening_the_tasks_page").to_owned(),
        TasksLoad::Failed(err) => tr!("settings.tasks.could_not_read_the_tasks_file", err),
        TasksLoad::Idle | TasksLoad::Loading if state.tasks().is_empty() => {
            tr!("common.loading").to_owned()
        }
        _ if state.tasks().is_empty() => tr!("settings.tasks.no_tasks_yet").to_owned(),
        _ => tr!(
            "settings.tasks.saved_run_with_or_the_button",
            count = state.tasks().len(),
            shortcut
        ),
    }
}
