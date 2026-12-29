//! Workspace wiring for tasks: Run Task entry points, running in the terminal, tasks file.
//!
//! Free functions over [`CresoWorkspace`] so the coordinator does not grow another `impl` file.

use std::path::PathBuf;

use creso_kit::{AppContext as _, ClipboardItem, Context, Window};
use creso_projects::tasks::{ensure_tasks_file, tasks_file_path};

use super::{TaskPicker, TaskPickerEvent, TaskRun};
use crate::actions::RunTask;
use crate::modals::ActiveModal;
use crate::workspace::CresoWorkspace;

type WorkspaceCx<'a> = Context<'a, CresoWorkspace>;

fn active_project_root(ws: &CresoWorkspace) -> Option<PathBuf> {
    ws.explorer.tree.as_ref().map(|idx| idx.root_path.clone())
}

/// Re-reads the active project's tasks file in the background.
pub(crate) fn reload_project_tasks(ws: &CresoWorkspace, cx: &mut WorkspaceCx<'_>) {
    let root = active_project_root(ws);
    ws.modal
        .tasks
        .update(cx, |tasks, cx| tasks.reload(root, cx));
}

/// `RunTask` action handler (default shortcut ⌘⌥R).
pub(crate) fn on_run_task(
    ws: &mut CresoWorkspace,
    _: &RunTask,
    window: &mut Window,
    cx: &mut WorkspaceCx<'_>,
) {
    open_run_task_picker(ws, window, cx);
}

/// Opens the Run Task picker (button, command palette, and shortcut).
pub(crate) fn open_run_task_picker(
    ws: &mut CresoWorkspace,
    window: &mut Window,
    cx: &mut WorkspaceCx<'_>,
) {
    reload_project_tasks(ws, cx);
    let tasks = ws.modal.tasks.clone();
    let picker = cx.new(|cx| TaskPicker::new(tasks, window, cx));
    let subscription = cx.subscribe_in(
        &picker,
        window,
        |ws, _, event: &TaskPickerEvent, window, cx| match event {
            TaskPickerEvent::Run(run) => {
                ws.dismiss_modal(window, cx);
                let run = with_environment(run.clone(), cx);
                run_task(ws, run, window, cx);
            }
            TaskPickerEvent::OpenTasksFile => {
                ws.dismiss_modal(window, cx);
                open_tasks_file(ws, window, cx);
            }
        },
    );
    ws.present_modal(
        ActiveModal::RunTask {
            picker: picker.clone(),
            _subscription: subscription,
        },
        None,
        window,
        cx,
    );
    picker.update(cx, |picker, cx| picker.focus(window, cx));
}

/// Runs a one-off command (e.g. `gh auth login`) in its own terminal tab of the built-in
/// terminal, leaving the fullscreen AI workspace so the terminal is visible.
pub(crate) fn run_command_in_terminal(
    ws: &mut CresoWorkspace,
    name: &str,
    command: &str,
    window: &mut Window,
    cx: &mut WorkspaceCx<'_>,
) {
    if ws.refuses_files(cx) {
        return;
    }
    let project = active_project_root(ws)
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_default();
    let run = TaskRun {
        name: name.to_owned(),
        project: project.clone(),
        cwd: project,
        spec: creso_terminal::CommandSpec {
            command: command.to_owned(),
            env: Vec::new(),
        },
        environment: Vec::new(),
    };
    if ws.agent_fullscreen_open {
        ws.with_chat(cx, |chat, cx| chat.toggle_agent_fullscreen(window, cx));
    }
    run_task(ws, run, window, cx);
}

/// Runs `run` in its own terminal tab, opening the terminal panel if it is hidden.
fn run_task(ws: &mut CresoWorkspace, run: TaskRun, window: &mut Window, cx: &mut WorkspaceCx<'_>) {
    let props = ws.terminal_layout_props();
    ws.terminal_open = true;
    ws.terminal
        .update(cx, |term, cx| term.run_task(run, props, window, cx));
    cx.notify();
}

/// Runs `run` again with the task's current saved definition (if it still exists).
pub(crate) fn rerun_task(
    ws: &mut CresoWorkspace,
    run: &TaskRun,
    window: &mut Window,
    cx: &mut WorkspaceCx<'_>,
) {
    let state = ws.modal.tasks.read(cx);
    let current = (state.root() == Some(run.project.as_path()))
        .then(|| state.tasks().iter().find(|task| task.name == run.name))
        .flatten()
        .map_or_else(
            || run.clone(),
            |task| TaskRun::from_task(task, &run.project),
        );
    let current = with_environment(current, cx);
    run_task(ws, current, window, cx);
}

/// `run` with the variables of its project's active environment as they are now.
fn with_environment(mut run: TaskRun, cx: &creso_kit::App) -> TaskRun {
    run.environment = crate::environments::launch_env(
        cx,
        &run.project,
        creso_projects::environments::LaunchTarget::Task,
    );
    run
}

/// Escape inside the picker's form returns to the task list instead of closing the modal.
pub(crate) fn close_task_form(
    ws: &CresoWorkspace,
    window: &mut Window,
    cx: &mut WorkspaceCx<'_>,
) -> bool {
    let Some(ActiveModal::RunTask { picker, .. }) = &ws.modal.active else {
        return false;
    };
    picker.update(cx, |picker, cx| picker.close_form(window, cx))
}

/// Forwards ↑/↓ to the picker while it is open.
pub(crate) fn move_task_picker_selection(
    ws: &CresoWorkspace,
    delta: isize,
    cx: &mut WorkspaceCx<'_>,
) {
    if let Some(ActiveModal::RunTask { picker, .. }) = &ws.modal.active {
        picker.update(cx, |picker, cx| picker.move_selection(delta, cx));
    }
}

/// Opens the project's tasks file in the editor, creating it (with a short header) first.
pub(crate) fn open_tasks_file(ws: &mut CresoWorkspace, window: &Window, cx: &mut WorkspaceCx<'_>) {
    let Some(root) = active_project_root(ws) else {
        ws.set_error(tr!("tasks.tasks.open_a_project_folder_to_edit"));
        cx.notify();
        return;
    };
    cx.spawn_in(window, async move |this, cx| {
        let result = cx
            .background_executor()
            .spawn(async move { ensure_tasks_file(&root) })
            .await;
        let _ = this.update_in(cx, |ws, window, cx| {
            match result {
                Ok(path) => {
                    ws.git.clear_active_diff();
                    ws.open_paths_async(vec![path], window, cx);
                    ws.set_info(tr!("tasks.tasks.opened_tasks_file_run_task_reloads"));
                }
                Err(err) => ws.set_error(tr!("tasks.tasks.could_not_open_the_tasks_file", err)),
            }
            cx.notify();
        });
    })
    .detach();
}

/// Copies the absolute path of the project's tasks file to the clipboard.
pub(crate) fn copy_tasks_file_path(ws: &mut CresoWorkspace, cx: &mut WorkspaceCx<'_>) {
    let Some(root) = active_project_root(ws) else {
        return;
    };
    let path = tasks_file_path(&root).display().to_string();
    cx.write_to_clipboard(ClipboardItem::new_string(path));
    ws.set_info(tr!("tasks.tasks.copied_tasks_file_path"));
    cx.notify();
}
