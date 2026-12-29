//! Workspace services invoked by the pull request view.
use std::collections::HashSet;
use std::path::{Path, PathBuf};

use creso_agents::ProviderId;
use creso_kit::{App, Window};

use crate::github_actions::GitHubHost;

#[derive(Debug)]
pub struct PullRequestPatch {
    pub project: PathBuf,
    pub title: String,
    pub revision: String,
    pub patch: String,
}

#[derive(Debug)]
pub struct PullRequestChat<'a> {
    pub project: &'a Path,
    /// When specified, run the agent in the PR's separate worktree.
    pub worktree: Option<PathBuf>,
    pub provider: ProviderId,
    pub prompt: String,
    pub title: String,
}

#[derive(Debug)]
pub struct ReviewTurnEnd {
    pub ok: bool,
    pub cancelled: bool,
    pub error: Option<String>,
    pub final_text: String,
}

/// Gets the id of the started chat, or why it did not start.
pub type ChatStarted = Box<dyn FnOnce(Result<String, String>, &mut App)>;
pub type ReviewTurnCallback = Box<dyn FnOnce(ReviewTurnEnd, &mut App)>;

pub trait PullRequestHost: GitHubHost {
    fn open_patch(&self, patch: PullRequestPatch, window: &mut Window, cx: &mut App);
    fn checkout(
        &self,
        project: PathBuf,
        number: u64,
        head: &str,
        window: &mut Window,
        cx: &mut App,
    );
    fn review_providers(&self, cx: &App) -> Vec<ProviderId>;
    fn posts_reviews(&self, cx: &App) -> bool;
    fn show_chat(&self, chat_id: &str, window: &mut Window, cx: &mut App);
    /// Starts a review or a merge-fix chat and calls `started` afterwards, never inside this
    /// call.
    fn start_chat(&self, chat: PullRequestChat<'_>, started: ChatStarted, cx: &mut App);
    /// Whether the open chat `id` works; `None` when it is not open.
    fn is_busy(&self, project: &Path, id: &str, cx: &App) -> Option<bool>;
    /// Working directories currently used by running or rewinding agent chats.
    fn active_worktrees(&self, project: &Path, cx: &App) -> HashSet<PathBuf>;
    fn send_prompt(&self, project: &Path, chat_id: &str, prompt: &str, cx: &mut App);
    /// Calls `callback` once when the turn of `project`'s chat `chat_id` ends.
    fn watch_turn_end(
        &self,
        project: &Path,
        chat_id: String,
        callback: ReviewTurnCallback,
        cx: &mut App,
    );
}
