//! Workspace services invoked by the pull request view.
use std::collections::HashSet;
use std::path::{Path, PathBuf};

use creso_agents::{LocalSessionId, ProviderId};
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
pub struct StartedChat {
    pub local_id: LocalSessionId,
    pub chat_id: String,
}

#[derive(Debug)]
pub struct ReviewTurnEnd {
    pub ok: bool,
    pub cancelled: bool,
    pub error: Option<String>,
    pub final_text: String,
}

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
    fn show_chat(&self, id: LocalSessionId, window: &mut Window, cx: &mut App);
    /// Starts a review or a merge-fix chat.
    ///
    /// # Errors
    ///
    /// Returns an error if the requested agent chat could not be started.
    fn start_chat(&self, chat: PullRequestChat<'_>, cx: &mut App) -> Result<StartedChat, String>;
    fn active_chat(&self, project: &Path, id: &str, cx: &App) -> Option<(LocalSessionId, bool)>;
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
