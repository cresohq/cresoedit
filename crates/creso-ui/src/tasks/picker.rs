//! Run Task picker: filter and run the project's tasks, and add, edit, rename or delete them.

use creso_projects::TaskDraft;
use creso_projects::tasks::{filter_tasks, remove_task, upsert_task};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{
    AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable, ScrollHandle,
    Subscription, Window,
};

use super::{ProjectTasks, TaskRun};

/// Requests from the picker to the workspace.
#[derive(Debug, Clone)]
pub(crate) enum TaskPickerEvent {
    /// Run this task in the terminal panel (the picker should close).
    Run(TaskRun),
    /// Open the tasks file in the editor (the picker should close).
    OpenTasksFile,
}

/// Inputs of the add/edit form.
pub(super) struct TaskForm {
    /// Index of the task being edited, `None` when adding.
    pub(super) editing: Option<usize>,
    pub(super) name: Entity<InputState>,
    pub(super) command: Entity<InputState>,
    pub(super) cwd: Entity<InputState>,
    pub(super) env: Entity<InputState>,
    pub(super) error: Option<String>,
    _subscriptions: Vec<Subscription>,
}

/// Modal entity behind the Run Task button, command, and shortcut.
pub(crate) struct TaskPicker {
    pub(super) tasks: Entity<ProjectTasks>,
    pub(super) filter: Entity<InputState>,
    pub(super) selected: usize,
    pub(super) scroll: ScrollHandle,
    pub(super) form: Option<TaskForm>,
    /// Index of a task whose delete button was clicked once (click again to confirm).
    pub(super) confirm_delete: Option<usize>,
    pub(super) focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<TaskPickerEvent> for TaskPicker {}

impl Focusable for TaskPicker {
    fn focus_handle(&self, _cx: &gpui_kit::App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl TaskPicker {
    pub(crate) fn new(
        tasks: Entity<ProjectTasks>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> Self {
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder("Run a task…"));
        let filter_sub = cx.subscribe_in(
            &filter,
            window,
            |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    this.selected = 0;
                    this.confirm_delete = None;
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => this.run_selected(window, cx),
                InputEvent::Focus | InputEvent::Blur => {}
            },
        );
        let tasks_sub = cx.observe(&tasks, |this, _, cx| {
            this.clamp_selection(cx);
            cx.notify();
        });
        Self {
            tasks,
            filter,
            selected: 0,
            scroll: ScrollHandle::new(),
            form: None,
            confirm_delete: None,
            focus_handle: cx.focus_handle(),
            _subscriptions: vec![filter_sub, tasks_sub],
        }
    }

    /// Focuses the filter input (or the first form field while editing).
    pub(crate) fn focus(&self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let input = self.form.as_ref().map_or(&self.filter, |form| &form.name);
        input.update(cx, |state, cx| state.focus(window, cx));
    }

    /// Indices into the task list that match the filter, in saved order.
    pub(super) fn visible_indices(&self, cx: &gpui_kit::App) -> Vec<usize> {
        let query = self.filter.read(cx).value();
        filter_tasks(self.tasks.read(cx).tasks(), &query)
    }

    fn clamp_selection(&mut self, cx: &gpui_kit::App) {
        let count = self.visible_indices(cx).len();
        self.selected = self.selected.min(count.saturating_sub(1));
    }

    /// Moves the list selection (↑/↓ while the picker is open).
    pub(crate) fn move_selection(&mut self, delta: isize, cx: &mut Context<'_, Self>) {
        if self.form.is_some() {
            return;
        }
        let count = self.visible_indices(cx).len();
        if count == 0 {
            return;
        }
        let next = self
            .selected
            .saturating_add_signed(delta)
            .min(count.saturating_sub(1));
        if next != self.selected {
            self.selected = next;
            self.scroll.scroll_to_item(next);
            cx.notify();
        }
    }

    /// Runs the task at list row `row` of the filtered list.
    pub(super) fn run_row(&self, row: usize, cx: &mut Context<'_, Self>) {
        let index = self.visible_indices(cx).get(row).copied();
        let tasks = self.tasks.read(cx);
        let run = tasks.root().and_then(|root| {
            let task = tasks.tasks().get(index?)?;
            Some(TaskRun::from_task(task, root))
        });
        if let Some(run) = run {
            cx.emit(TaskPickerEvent::Run(run));
        }
    }

    fn run_selected(&self, _window: &mut Window, cx: &mut Context<'_, Self>) {
        self.run_row(self.selected, cx);
    }

    /// Opens the form to add a task (`None`) or edit the task at `index`.
    pub(super) fn open_form(
        &mut self,
        editing: Option<usize>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let draft = editing
            .and_then(|index| self.tasks.read(cx).tasks().get(index))
            .map_or_else(TaskDraft::default, TaskDraft::from_task);
        let mut field = |value: String, placeholder: &'static str, cx: &mut Context<'_, Self>| {
            cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(placeholder)
                    .default_value(value)
            })
        };
        let name = field(draft.name, "Name, e.g. Test", cx);
        let command = field(draft.command, "Command, e.g. cargo test --workspace", cx);
        let cwd = field(draft.cwd, "Working directory (default: project root)", cx);
        let env = field(draft.env, "Environment, e.g. RUST_LOG=debug; PORT=3000", cx);
        let subscriptions = [&name, &command, &cwd, &env]
            .into_iter()
            .map(|input| {
                cx.subscribe_in(input, window, |this, _, event: &InputEvent, window, cx| {
                    if matches!(event, InputEvent::PressEnter { .. }) {
                        this.save_form(window, cx);
                    }
                })
            })
            .collect();
        name.update(cx, |state, cx| state.focus(window, cx));
        self.form = Some(TaskForm {
            editing,
            name,
            command,
            cwd,
            env,
            error: None,
            _subscriptions: subscriptions,
        });
        self.confirm_delete = None;
        cx.notify();
    }

    /// Leaves the form without saving. Returns `false` if no form was open.
    pub(crate) fn close_form(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> bool {
        if self.form.take().is_none() {
            return false;
        }
        self.focus(window, cx);
        cx.notify();
        true
    }

    /// Validates the form and saves the task list.
    pub(super) fn save_form(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let Some(form) = &self.form else {
            return;
        };
        let draft = TaskDraft {
            name: form.name.read(cx).value().to_string(),
            command: form.command.read(cx).value().to_string(),
            cwd: form.cwd.read(cx).value().to_string(),
            env: form.env.read(cx).value().to_string(),
        };
        let editing = form.editing;
        let current = self.tasks.read(cx).tasks().to_vec();
        match draft.to_task(&current, editing) {
            Ok(task) => {
                let name = task.name.clone();
                let next = upsert_task(&current, editing, task);
                let selected = next.iter().position(|task| task.name == name);
                self.tasks.update(cx, |tasks, cx| tasks.replace(next, cx));
                self.filter
                    .update(cx, |state, cx| state.set_value("", window, cx));
                self.selected = selected.unwrap_or(0);
                self.close_form(window, cx);
            }
            Err(err) => {
                if let Some(form) = &mut self.form {
                    form.error = Some(err.to_string());
                }
                cx.notify();
            }
        }
    }

    /// First click arms the delete button of `index`; the second click deletes the task.
    pub(super) fn delete_clicked(&mut self, index: usize, cx: &mut Context<'_, Self>) {
        if self.confirm_delete != Some(index) {
            self.confirm_delete = Some(index);
            cx.notify();
            return;
        }
        self.confirm_delete = None;
        let next = remove_task(self.tasks.read(cx).tasks(), index);
        self.tasks.update(cx, |tasks, cx| tasks.replace(next, cx));
    }
}
