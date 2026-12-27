//! Pure helpers describing a task run in the terminal panel (labels, status, spawn spec).

use std::path::{Path, PathBuf};

use creso_projects::ProjectTask;
use creso_projects::environments::merge_env;
use creso_terminal::{CommandSpec, TerminalExit};

/// Everything the terminal panel needs to start (or restart) one task.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskRun {
    /// Task name; also the terminal tab label.
    pub name: String,
    /// Project root the task belongs to; with `name` the key for "same task" restarts.
    pub project: PathBuf,
    /// Resolved working directory.
    pub cwd: PathBuf,
    /// Command line and the task's own environment variables.
    pub spec: CommandSpec,
    /// Variables of the project's active environment when the run was requested; the task's
    /// own variables override them.
    pub environment: Vec<(String, String)>,
}

impl TaskRun {
    /// Builds the run for `task` in the project at `project_root`.
    pub fn from_task(task: &ProjectTask, project_root: &Path) -> Self {
        Self {
            name: task.name.clone(),
            project: project_root.to_path_buf(),
            cwd: task.resolved_cwd(project_root),
            spec: CommandSpec {
                command: task.command.clone(),
                env: task
                    .env
                    .iter()
                    .map(|(key, value)| (key.clone(), value.clone()))
                    .collect(),
            },
            environment: Vec::new(),
        }
    }

    /// What the PTY runs: the command with the environment's variables under the task's own.
    pub(crate) fn launch_spec(&self) -> CommandSpec {
        CommandSpec {
            command: self.spec.command.clone(),
            env: merge_env(&self.environment, &self.spec.env),
        }
    }

    /// `true` when `other` runs the same saved task (same project and name).
    pub(crate) fn same_task(&self, other: &Self) -> bool {
        self.project == other.project && self.name == other.name
    }
}

/// Observable state of a task tab.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum TaskTabState<'a> {
    /// The command is still running.
    Running,
    /// The command ended with this status.
    Exited(&'a TerminalExit),
    /// The PTY closed but the exit status could not be read.
    Ended,
}

impl<'a> TaskTabState<'a> {
    /// Derives the state from a session's liveness and recorded exit status.
    pub(crate) const fn from_session(alive: bool, exit: Option<&'a TerminalExit>) -> Self {
        match (alive, exit) {
            (true, _) => Self::Running,
            (false, Some(exit)) => Self::Exited(exit),
            (false, None) => Self::Ended,
        }
    }

    /// `true` while the task is running (the Stop button is shown).
    pub(crate) const fn is_running(&self) -> bool {
        matches!(self, Self::Running)
    }

    /// Header status text for the active task tab.
    pub(crate) fn status_hint(&self) -> String {
        match self {
            Self::Running => tr!("terminal.run_state.running").to_owned(),
            Self::Exited(exit) if exit.success() => {
                tr!("terminal.run_state.finished_press_enter_to_run_again").to_owned()
            }
            Self::Exited(exit) => tr!(
                "terminal.run_state.failed_press_enter_to_run_again",
                describe = exit.describe()
            ),
            Self::Ended => tr!("terminal.run_state.ended_press_enter_to_run_again").to_owned(),
        }
    }
}

/// Terminal tab label for a task: a state marker, the task name, and a failing exit code.
pub(crate) fn task_tab_label(name: &str, state: &TaskTabState<'_>) -> String {
    match state {
        TaskTabState::Running => format!("● {name}"),
        TaskTabState::Exited(exit) if exit.success() => format!("✓ {name}"),
        TaskTabState::Exited(exit) if exit.signal.is_some() => format!("■ {name}"),
        TaskTabState::Exited(exit) => format!("✗ {name} ({})", exit.code),
        TaskTabState::Ended => format!("■ {name}"),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    fn exit(code: u32, signal: Option<&str>) -> TerminalExit {
        TerminalExit {
            code,
            signal: signal.map(str::to_owned),
        }
    }

    #[test]
    fn run_resolves_cwd_and_env() {
        let mut env = BTreeMap::new();
        env.insert("PORT".to_owned(), "3000".to_owned());
        let task = ProjectTask {
            name: "Dev".to_owned(),
            command: "npm run dev".to_owned(),
            cwd: Some("web".to_owned()),
            env,
        };
        let run = TaskRun::from_task(&task, Path::new("/p"));
        assert_eq!(run.name, "Dev");
        assert_eq!(run.cwd, Path::new("/p/web"));
        assert_eq!(run.spec.command, "npm run dev");
        assert_eq!(run.spec.env, vec![("PORT".to_owned(), "3000".to_owned())]);

        // The task's own variables win over the active environment.
        let mut with_env = run.clone();
        with_env.environment = vec![
            ("PORT".to_owned(), "8080".to_owned()),
            ("API".to_owned(), "staging".to_owned()),
        ];
        assert_eq!(
            with_env.launch_spec().env,
            vec![
                ("PORT".to_owned(), "3000".to_owned()),
                ("API".to_owned(), "staging".to_owned()),
            ]
        );

        let mut edited = task.clone();
        edited.command = "npm start".to_owned();
        assert!(run.same_task(&TaskRun::from_task(&edited, Path::new("/p"))));
        assert!(!run.same_task(&TaskRun::from_task(&task, Path::new("/other"))));
    }

    #[test]
    fn state_follows_session() {
        let ok = exit(0, None);
        assert_eq!(
            TaskTabState::from_session(true, None),
            TaskTabState::Running
        );
        assert_eq!(
            TaskTabState::from_session(true, Some(&ok)),
            TaskTabState::Running
        );
        assert_eq!(
            TaskTabState::from_session(false, Some(&ok)),
            TaskTabState::Exited(&ok)
        );
        assert_eq!(TaskTabState::from_session(false, None), TaskTabState::Ended);
        assert!(TaskTabState::Running.is_running());
        assert!(!TaskTabState::Ended.is_running());
    }

    #[test]
    fn labels_and_hints_show_exit_code() {
        let ok = exit(0, None);
        let failed = exit(101, None);
        let stopped = exit(1, Some("Interrupt: 2"));
        assert_eq!(task_tab_label("Test", &TaskTabState::Running), "● Test");
        assert_eq!(task_tab_label("Test", &TaskTabState::Exited(&ok)), "✓ Test");
        assert_eq!(
            task_tab_label("Test", &TaskTabState::Exited(&failed)),
            "✗ Test (101)"
        );
        assert_eq!(
            task_tab_label("Test", &TaskTabState::Exited(&stopped)),
            "■ Test"
        );
        assert_eq!(task_tab_label("Test", &TaskTabState::Ended), "■ Test");

        assert_eq!(TaskTabState::Running.status_hint(), "Running");
        assert!(
            TaskTabState::Exited(&ok)
                .status_hint()
                .starts_with("Finished")
        );
        assert_eq!(
            TaskTabState::Exited(&failed).status_hint(),
            "Failed, exit code 101 (press Enter to run again)"
        );
        assert!(
            TaskTabState::Exited(&stopped)
                .status_hint()
                .contains("stopped (Interrupt: 2)")
        );
    }
}
