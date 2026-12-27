//! Agent background commands followed in a read-only terminal tab: which task a tab follows,
//! how it learns the task ended, and what the tab shows.
//!
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use creso_agents::{BackgroundTask, BackgroundTaskState, LocalSessionId};
use creso_ui_shared::background_task::FollowKey;

/// Program that follows the output file (`tail -n +1 -F <file>`).
pub(super) const FOLLOW_PROGRAM: &str = "tail";

/// Longest task name shown in a tab before it is cut with `…`.
const MAX_TAB_NAME_CHARS: usize = 40;

/// A background command the user asked to read along with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FollowedTask {
    pub key: FollowKey,
    /// Tab name, from the task.
    pub name: String,
    /// File the agent CLI writes the command's output to.
    pub output_file: PathBuf,
}

impl FollowedTask {
    /// The task as a followed command, or `None` when it has no output to read.
    pub fn from_task(local_id: LocalSessionId, task: &BackgroundTask) -> Option<Self> {
        let output_file = task.followable_output()?.to_path_buf();
        Some(Self {
            key: FollowKey {
                local_id,
                task_id: task.id.clone(),
            },
            name: tab_name(task),
            output_file,
        })
    }
}

/// Arguments for [`FOLLOW_PROGRAM`]: the whole file so far, then new output as it arrives.
///
/// `-F` keeps waiting when the file does not exist yet.
pub(super) fn follow_args(output_file: &Path) -> [OsString; 5] {
    [
        OsString::from("-n"),
        OsString::from("+1"),
        OsString::from("-F"),
        OsString::from("--"),
        output_file.as_os_str().to_owned(),
    ]
}

/// The task's name (or its command line), cut to fit a tab.
fn tab_name(task: &BackgroundTask) -> String {
    let name = [task.name.trim(), task.description.trim()]
        .into_iter()
        .find(|text| !text.is_empty())
        .unwrap_or_else(|| tr!("terminal.background_follow.background_command"));
    let first_line = name.lines().next().unwrap_or(name);
    if first_line.chars().count() <= MAX_TAB_NAME_CHARS {
        return first_line.to_owned();
    }
    let mut cut: String = first_line.chars().take(MAX_TAB_NAME_CHARS - 1).collect();
    cut.push('…');
    cut
}

/// How a followed task ended, as far as the tab knows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum FollowEnding {
    Completed,
    Failed,
    Stopped,
    /// The task was gone before the agent said how it ended.
    Unknown,
}

impl From<BackgroundTaskState> for FollowEnding {
    fn from(state: BackgroundTaskState) -> Self {
        match state {
            BackgroundTaskState::Completed => Self::Completed,
            BackgroundTaskState::Failed => Self::Failed,
            BackgroundTaskState::Stopped => Self::Stopped,
            BackgroundTaskState::Running | BackgroundTaskState::Paused => Self::Unknown,
        }
    }
}

impl FollowEnding {
    /// Word for the closing line and the panel hint.
    pub(super) fn verb(self) -> &'static str {
        match self {
            Self::Completed => tr!("terminal.background_follow.completed"),
            Self::Failed => tr!("terminal.background_follow.failed"),
            Self::Stopped => tr!("terminal.background_follow.stopped"),
            Self::Unknown => tr!("terminal.background_follow.ended"),
        }
    }
}

/// Tab strip label: `● name` while the task runs, then how it ended.
pub(super) fn follow_tab_label(name: &str, ended: Option<FollowEnding>) -> String {
    match ended {
        None => format!("● {name}"),
        Some(FollowEnding::Completed) => format!("✓ {name}"),
        Some(FollowEnding::Failed) => format!("✗ {name}"),
        Some(FollowEnding::Stopped | FollowEnding::Unknown) => format!("■ {name}"),
    }
}

/// Dimmed line appended below the output once the task ended.
pub(super) fn ended_notice(ending: FollowEnding) -> String {
    format!(
        "\r\n\x1b[2m[{}]\x1b[0m\r\n",
        tr!(
            "terminal.background_follow.background_task",
            verb = ending.verb()
        )
    )
}

/// Shown in the middle of a follow tab while its command has not written anything yet.
pub(super) const NO_OUTPUT_HINT: creso_i18n::Key =
    tr_key!("terminal.background_follow.no_output_yet_the_command_is");

/// The hint over an empty follow tab: only while the task runs and nothing is on screen or in
/// scrollback. Once it ended, the closing line says so instead.
pub(super) fn no_output_hint(task_running: bool, has_output: bool) -> Option<&'static str> {
    if task_running && !has_output {
        Some(NO_OUTPUT_HINT.text())
    } else {
        None
    }
}

#[cfg(test)]
mod tests;
