//! The delegated runs going on, and what a finished one returns.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use super::history::{History, Reply};
use crate::creso_mcp::delegation::{
    DelegateRequest, DelegationOutcome, DelegationStatus, ResolvedTarget, RunDetails,
};
use crate::{
    AccountProfile, ChatMessage, ChatMessageRole, LocalSessionId, collect_chat_edited_files,
};

/// What a run may still try when its agent hits its usage limit.
#[derive(Debug, Clone, Default)]
pub(super) struct RunFallback {
    /// The task, while it may still be retried once on another target.
    pub(super) request: Option<DelegateRequest>,
    /// Target ids the task already ran on.
    pub(super) tried: Vec<String>,
    /// How CresoEdit picked the agent, reported with the result.
    pub(super) note: Option<String>,
    /// A first run of a `delegate_task` call: a usage limit retries it or ends it as skipped.
    /// Follow-ups keep their failure.
    pub(super) retryable: bool,
}

/// One delegated run in progress.
#[derive(Debug)]
pub(super) struct RunEntry {
    /// Run id.
    pub(super) run_id: u64,
    /// Hidden session that does the work.
    pub(super) child: LocalSessionId,
    /// Project the delegating chat belongs to (canonical workspace path).
    pub(super) project: PathBuf,
    /// Chat that delegated.
    pub(super) parent_chat_id: String,
    /// Tool call in that chat that shows the run.
    pub(super) launch_call_id: String,
    /// The agent that runs.
    pub(super) target: ResolvedTarget,
    /// Where the result goes (the waiting MCP call).
    pub(super) reply: Option<Reply>,
    pub(super) started: Instant,
    /// Time limit of this run.
    pub(super) limit: Duration,
    pub(super) read_only: bool,
    pub(super) background: bool,
    pub(super) role: Option<String>,
    pub(super) first_message: usize,
    pub(super) initial_tokens: u64,
    pub(super) initial_cost: f64,
    pub(super) fallback: RunFallback,
}

/// The delegated runs going on across all chats.
#[derive(Debug, Default)]
pub struct DelegationBook {
    next_id: u64,
    pub(super) runs: Vec<RunEntry>,
    pub(super) history: History,
}

impl DelegationBook {
    /// Runs going on.
    #[must_use]
    pub const fn running(&self) -> usize {
        self.runs.len()
    }

    /// Whether another run may start under `max_parallel`.
    #[must_use]
    pub(super) fn can_start(&self, max_parallel: u32) -> bool {
        u32::try_from(self.runs.len()).is_ok_and(|running| running < max_parallel)
    }

    /// A fresh run id.
    pub(super) fn next_run_id(&mut self) -> u64 {
        if self.next_id == 0 {
            // Avoid reusing ids persisted in an earlier chat after a restart.
            self.next_id = epoch_ms();
        }
        self.next_id = self.next_id.wrapping_add(1);
        self.next_id
    }

    /// Records a started run.
    pub(super) fn insert(&mut self, entry: RunEntry) {
        self.runs.push(entry);
    }

    /// Removes and returns run `run_id`; `None` when it already ended.
    pub(super) fn take(&mut self, run_id: u64) -> Option<RunEntry> {
        let index = self.runs.iter().position(|run| run.run_id == run_id)?;
        Some(self.runs.remove(index))
    }

    /// Run `run_id`, while it is going on.
    pub(super) fn run(&self, run_id: u64) -> Option<&RunEntry> {
        self.runs.iter().find(|run| run.run_id == run_id)
    }

    /// Run `run_id`, to change it.
    pub(super) fn run_mut(&mut self, run_id: u64) -> Option<&mut RunEntry> {
        self.runs.iter_mut().find(|run| run.run_id == run_id)
    }

    /// The run done by hidden session `child`.
    #[must_use]
    pub(super) fn run_of_child(&self, child: LocalSessionId) -> Option<&RunEntry> {
        self.runs.iter().find(|run| run.child == child)
    }

    /// Runs a chat started.
    #[must_use]
    pub(super) fn runs_of_chat(&self, project: &Path, chat_id: &str) -> Vec<u64> {
        self.runs
            .iter()
            .filter(|run| run.project == project && run.parent_chat_id == chat_id)
            .map(|run| run.run_id)
            .collect()
    }

    /// Runs in `project` whose delegating chat or subagent session is gone. `is_live` tells
    /// whether the chat with the given id and the given subagent session still exist.
    #[must_use]
    pub(super) fn orphaned_runs(
        &self,
        project: &Path,
        is_live: impl Fn(&str, LocalSessionId) -> bool,
    ) -> Vec<u64> {
        self.runs
            .iter()
            .filter(|run| run.project == project && !is_live(&run.parent_chat_id, run.child))
            .map(|run| run.run_id)
            .collect()
    }

    /// The run a chat's subagent block `launch_call_id` shows.
    #[must_use]
    pub(super) fn run_of_launch(
        &self,
        project: &Path,
        chat_id: &str,
        launch_call_id: &str,
    ) -> Option<u64> {
        self.runs
            .iter()
            .find(|run| {
                run.project == project
                    && run.parent_chat_id == chat_id
                    && run.launch_call_id == launch_call_id
            })
            .map(|run| run.run_id)
    }
}

/// A provider may refresh its account hint while a session is connected.
pub(super) fn same_account(before: &ResolvedTarget, after: &ResolvedTarget) -> bool {
    before.id == after.id
        && before.provider == after.provider
        && match (&before.profile, &after.profile) {
            (None, None) => true,
            (Some(a), Some(b)) => {
                a.id == b.id
                    && a.config_dir == b.config_dir
                    && a.uses_api_key() == b.uses_api_key()
                    && a.ollama == b.ollama
                    && custom_server_access(a) == custom_server_access(b)
            }
            _ => false,
        }
}

/// Address of the custom server `profile` runs on and whether it has a key: a server keeps its
/// profile when these change in Settings.
fn custom_server_access(profile: &AccountProfile) -> Option<(&str, bool)> {
    let server = profile.custom_server.as_ref()?;
    Some((&server.base_url, server.has_api_key))
}

/// The subagent's final answer and the files it changed (relative to `cwd` when inside it).
#[must_use]
pub(super) fn child_result(
    messages: &[Arc<ChatMessage>],
    cwd: &Path,
) -> (Option<String>, Vec<String>) {
    let answer = messages
        .iter()
        .rfind(|message| message.role == ChatMessageRole::Assistant)
        .map(|message| message.text.trim().to_owned())
        .filter(|text| !text.is_empty());
    let files = collect_chat_edited_files(messages.iter().map(AsRef::as_ref), cwd)
        .into_iter()
        .map(|path| {
            path.strip_prefix(cwd)
                .map_or_else(|_| path.clone(), Path::to_path_buf)
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    (answer, files)
}

/// Builds the result of a run that ended with `status`.
#[must_use]
pub(super) fn outcome(
    target: &ResolvedTarget,
    status: DelegationStatus,
    result: (Option<String>, Vec<String>),
    error: Option<String>,
) -> DelegationOutcome {
    let (answer, changed_files) = result;
    DelegationOutcome {
        status,
        agent: target.label(),
        target: target.id.clone(),
        answer,
        changed_files,
        error,
        details: RunDetails::default(),
    }
}

/// The current time in milliseconds since the UNIX epoch.
fn epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| {
            u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
        })
}

#[cfg(test)]
pub(super) mod tests;
