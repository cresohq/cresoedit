//! Saved tasks running in their own terminal tabs: start, restart, stop, and status.

use creso_terminal::TerminalSession;
use gpui_kit::{Context, Window};

use super::{TerminalLayoutProps, TerminalTab, TerminalView};
use crate::tasks::{TaskRun, TaskTabState, task_tab_label};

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
    pub(crate) fn run_task(
        &mut self,
        run: TaskRun,
        layout: TerminalLayoutProps,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.layout = layout;
        self.visible = true;
        self.restart_task(run, window, cx);
    }

    /// Starts `run`, replacing the session of an existing tab for the same task.
    pub(super) fn restart_task(
        &mut self,
        run: TaskRun,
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
        // Stop the previous run before starting the new one so they never overlap.
        if let Some(tab) = existing.and_then(|index| self.tabs.get(index)) {
            tab.session.interrupt();
        }
        match TerminalSession::spawn_command(Some(&run.cwd), grid.0, grid.1, &run.spec) {
            Ok(session) => {
                let id = match existing.and_then(|index| self.tabs.get_mut(index)) {
                    Some(tab) => {
                        // Dropping the old session reaps its process off this thread.
                        tab.session = std::sync::Arc::new(session);
                        tab.frame = None;
                        tab.last_grid = grid;
                        tab.label.clone_from(&run.name);
                        tab.task = Some(run);
                        tab.shown_alive = true;
                        tab.id
                    }
                    None => self.push_tab(run.name.clone(), session, Some(run), grid),
                };
                self.activate_new_session(id, window, cx);
            }
            Err(err) => self.report_spawn_error(&err, cx),
        }
        cx.notify();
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
