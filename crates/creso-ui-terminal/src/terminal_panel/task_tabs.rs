//! Saved tasks running in their own terminal tabs: start, restart, stop, and status.

use creso_kit::{Context, Window};
use creso_terminal::TerminalSession;

use std::path::PathBuf;
use std::time::Duration;

use super::{TerminalLayoutProps, TerminalTab, TerminalView, TerminalViewEvent};

/// How long a restart waits for the previous run to exit before starting anyway.
const STOP_WAIT_STEP: Duration = Duration::from_millis(25);
const STOP_WAIT_STEPS: u32 = 80;
use super::run_state::{TaskRun, TaskTabState, task_tab_label};

impl TerminalTab {
    /// Current state of a task tab (`None` for interactive shells).
    pub(super) fn task_state(&self) -> Option<TaskTabState<'_>> {
        self.task.as_ref()?;
        Some(TaskTabState::from_session(
            self.session.is_alive(),
            self.session.exit_status(),
        ))
    }

    /// Label drawn in the tab strip (task tabs show their state and exit code).
    pub(super) fn display_label(&self) -> String {
        if let Some(label) = self.follow_label() {
            return label;
        }
        match (&self.task, self.task_state()) {
            (Some(run), Some(state)) => task_tab_label(&run.name, &state),
            _ => self.label.clone(),
        }
    }

    /// `true` when a task tab ended since the strip was last drawn.
    pub(super) fn task_ended_unseen(&self) -> bool {
        self.task.is_some() && self.shown_alive && !self.session.is_alive()
    }
}

impl TerminalView {
    /// Reveals the panel and runs `run` in its task tab.
    ///
    /// A task always has at most one tab: running it again restarts it in that tab, stopping
    /// the previous run first if it is still going.
    pub fn run_task(
        &mut self,
        run: TaskRun,
        layout: TerminalLayoutProps,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.set_layout(layout);
        self.visible = true;
        self.restart_task(run, window, cx);
    }

    /// Starts `run` in the tab of the same task, stopping a previous run that is still going.
    ///
    /// The new process only starts once the old one has exited (or after a short timeout), so
    /// servers on a fixed port do not collide with their previous instance.
    pub(super) fn restart_task(
        &mut self,
        run: TaskRun,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        // The user may switch projects while the previous run is still stopping.
        let project = self.layout.project_root.clone();
        let running = self
            .tabs
            .iter()
            .find(|tab| tab.task.as_ref().is_some_and(|other| other.same_task(&run)))
            .map(|tab| std::sync::Arc::clone(&tab.session))
            .filter(|session| session.is_alive());
        let Some(previous) = running else {
            self.start_task_session(run, project, window, cx);
            return;
        };
        previous.terminate();
        cx.spawn_in(window, async move |this, cx| {
            for _ in 0..STOP_WAIT_STEPS {
                if !previous.is_alive() {
                    break;
                }
                cx.background_executor().timer(STOP_WAIT_STEP).await;
            }
            let _ = this.update_in(cx, |view, window, cx| {
                view.start_task_session(run, project, window, cx);
            });
        })
        .detach();
    }

    fn start_task_session(
        &mut self,
        run: TaskRun,
        project: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.refresh_char_width(window, cx);
        let grid = self.estimate_grid(window);
        self.error = None;
        let existing = self
            .tabs
            .iter()
            .position(|tab| tab.task.as_ref().is_some_and(|other| other.same_task(&run)));
        match TerminalSession::spawn_task_in_shell(
            Some(&run.cwd),
            grid.0,
            grid.1,
            &run.launch_spec(),
            if cfg!(windows) {
                &self.layout.shell
            } else {
                ""
            },
            self.layout.terminal.scrollback,
        ) {
            Ok(session) => {
                let id = if let Some(tab) = existing.and_then(|index| self.tabs.get_mut(index)) {
                    // Dropping the old session reaps its process off this thread.
                    tab.session = std::sync::Arc::new(session);
                    tab.frame = None;
                    tab.last_grid = grid;
                    tab.label.clone_from(&run.name);
                    tab.task = Some(run);
                    tab.shown_alive = true;
                    tab.id
                } else {
                    let label = run.name.clone();
                    self.push_tab(label, session, Some(run), grid, project.clone())
                };
                match project {
                    Some(project) if self.layout.project_root.as_ref() != Some(&project) => {
                        self.last_active.remember(&project, id);
                    }
                    _ => self.activate_new_session(id, window, cx),
                }
            }
            Err(err) => self.report_spawn_error(&err, cx),
        }
        cx.notify();
    }

    /// Enter in an ended task tab: ask the workspace to run the task's current definition.
    pub(super) fn request_rerun(&self, run: TaskRun, cx: &mut Context<'_, Self>) {
        let _ = self;
        cx.emit(TerminalViewEvent::RerunTask(run));
    }

    /// Stops the task running in the active tab (`Ctrl+C`, then `SIGHUP` on a second press).
    pub(super) fn stop_active_task(&self) {
        if let Some(tab) = self.active_tab()
            && tab.task.is_some()
        {
            tab.session.interrupt();
        }
    }

    /// Records the drawn liveness of task tabs; returns `true` if any changed.
    pub(super) fn sync_task_liveness(&mut self) -> bool {
        let mut changed = false;
        for tab in self.tabs.iter_mut().filter(|tab| tab.task.is_some()) {
            let alive = tab.session.is_alive();
            if tab.shown_alive != alive {
                tab.shown_alive = alive;
                changed = true;
            }
        }
        changed
    }
}
