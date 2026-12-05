//! Settings → Tasks: the current project's saved tasks and its tasks file.

use creso_projects::tasks::tasks_file_path;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme, Sizable};
use gpui_kit::{Context, Div, ParentElement, Styled, div};

use super::section::{SettingsSection, settings_page};
use crate::tasks::TasksLoad;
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
        "Tasks file",
        query,
        &["tasks", "run task", "commands", "tasks.toml"],
    );
    let Some(root) = state.root().map(std::path::Path::to_path_buf) else {
        file.row("Project tasks", &["tasks"], |label| {
            ws.render_setting_row(
                label,
                "Open a project folder to save tasks for it",
                div(),
                cx,
            )
        });
        return settings_page([file.finish(muted)]);
    };
    let path = tasks_file_path(&root).display().to_string();
    file.row("Tasks file", &["open", "copy", "path"], |label| {
        ws.render_setting_row(
            label,
            format!("{path} · Copy the path to reuse the file in another project"),
            div()
                .flex()
                .flex_row()
                .gap_1()
                .child(
                    Button::new("settings-tasks-open")
                        .small()
                        .label("Open")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.dismiss_modal(window, cx);
                            crate::tasks::open_tasks_file(this, window, cx);
                        })),
                )
                .child(
                    Button::new("settings-tasks-copy")
                        .small()
                        .ghost()
                        .label("Copy path")
                        .on_click(cx.listener(|this, _, _, cx| {
                            crate::tasks::copy_tasks_file_path(this, cx);
                        })),
                ),
            cx,
        )
    });

    let mut list = SettingsSection::new("Project tasks", query, &["tasks", "run task"]);
    let summary = match state.load_state() {
        TasksLoad::Failed(err) => format!("Could not read the tasks file: {err}"),
        TasksLoad::Idle | TasksLoad::Loading if state.tasks().is_empty() => "Loading…".to_owned(),
        _ if state.tasks().is_empty() => "No tasks yet".to_owned(),
        _ => format!(
            "{} saved · Run with ⌘⌥R or the ▶ button in the terminal",
            state.tasks().len()
        ),
    };
    list.row(
        "Manage tasks",
        &["add", "edit", "rename", "delete"],
        |label| {
            ws.render_setting_row(
                label,
                summary,
                Button::new("settings-tasks-edit")
                    .small()
                    .primary()
                    .label("Edit tasks…")
                    .on_click(cx.listener(|this, _, window, cx| {
                        crate::tasks::open_run_task_picker(this, window, cx);
                    })),
                cx,
            )
        },
    );
    for task in state.tasks() {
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
