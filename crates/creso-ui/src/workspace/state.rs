//! Window-local state for the workspace's Git, search, Explorer, and modal features.

use crate::settings_modal::SettingsModalState;
use creso_core::DocumentId;
use creso_git::{BranchInfo, CommitNode, GitIdentity, GitRepo, RepoSummary, StashEntry};
use creso_kit::component::diff::DiffMode;
use creso_kit::component::input::{InputState, TextareaState};
use creso_kit::{Entity, FocusHandle, Subscription, Task, UniformListScrollHandle};
use creso_projects::{ExplorerTree, ProjectFile, ProjectWatcher, TextSearchResult};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
};

use crate::git_panel::diff_header::DiffHeaderMeasure;
use crate::git_panel::{
    ActiveDiffView, AiCommitGenState, GitChangeKey, GitOperationStatus, GitPanelCollapseState,
    GitPanelSection, PendingDiscard,
};
use crate::modals::ActiveModal;

use super::{
    ExplorerPrompt, ProjectSearchInputs, SidebarUndoOp, explorer, git_ops, git_pending_commit,
    git_queue, git_worktree, input_history, quick_open_index, search,
};

/// Monotonic request counter that drops stale async Git diff results when a newer diff is
/// requested or the diff view is closed / replaced by navigation.
#[derive(Debug, Default)]
pub(crate) struct DiffRequestGate {
    current: u64,
}

impl DiffRequestGate {
    /// Starts a new diff request and returns its token.
    pub(crate) const fn begin(&mut self) -> u64 {
        self.current = self.current.wrapping_add(1);
        self.current
    }

    /// Invalidates any in-flight diff request so its result is dropped on arrival.
    pub(crate) const fn invalidate(&mut self) {
        self.current = self.current.wrapping_add(1);
    }

    /// Returns `true` only when `request` is still the latest diff request.
    #[must_use]
    pub(crate) const fn is_current(&self, request: u64) -> bool {
        self.current == request
    }
}

pub(crate) struct GitWorkspaceState {
    pub(crate) repo: Option<GitRepo>,
    /// Set while the project's repository exists but Git refuses to open it.
    pub(crate) untrusted: Option<std::sync::Arc<creso_git::UntrustedRepository>>,
    /// Monotonic id for the in-flight [`super::CresoWorkspace::discover_and_refresh_git`] task (0 = idle).
    pub(crate) discover_epoch: u64,
    /// Shared so periodic consumers (Remote Companion sync) clone a pointer, not every entry.
    pub(crate) summary: Option<std::sync::Arc<RepoSummary>>,
    /// What the user was told when the last refresh could not read the repository.
    pub(super) read_failure: Option<String>,
    pub(crate) branches: Vec<BranchInfo>,
    pub(crate) submodules: Vec<crate::git_panel::submodules::SubmoduleGitState>,
    pub(crate) worktree: git_worktree::GitWorktreeState,
    pub(crate) queue: git_queue::GitOpQueue<git_ops::GitQueuedJob>,
    pub(crate) file_changes: git_ops::FileChangeRefresh,
    /// Commits submitted per repository that are still queued or running.
    pub(crate) pending_commits: git_pending_commit::PendingCommits,
    pub(crate) operation_status: Option<GitOperationStatus>,
    /// Cancels the running network operation (push, pull, fetch, sync, publish), if any.
    pub(crate) remote_cancel: Option<creso_git::GitCancelToken>,
    pub(crate) identity: Option<GitIdentity>,
    /// Shared with the Git panel's pushed model, which compares it by pointer.
    pub(crate) history: std::sync::Arc<Vec<CommitNode>>,
    pub(crate) stashes: std::sync::Arc<Vec<StashEntry>>,
    pub(crate) section: GitPanelSection,
    pub(crate) collapse: GitPanelCollapseState,
    pub(crate) commit_input: Entity<TextareaState>,
    pub(super) commit_history_nav: HashMap<PathBuf, input_history::FieldHistoryCursor>,
    /// Tracks the background AI commit-message request (idle / collecting / agent turn).
    pub(crate) ai_commit_gen: AiCommitGenState,
    /// Repository root targeted by the in-flight AI commit-message request.
    pub(crate) ai_commit_gen_repo: Option<PathBuf>,
    pub(crate) pending_ai_commit_text: Option<(Option<PathBuf>, String)>,
    pub(crate) active_diff: Option<ActiveDiffView>,
    /// Conflicted file whose first conflict is shown once it is open.
    pub(super) conflict_to_show: Option<PathBuf>,
    /// File opened from the Git panel whose first change is shown once its gutter marks are known.
    pub(super) change_to_show: Option<PathBuf>,
    pub(crate) diff_request: DiffRequestGate,
    pub(crate) pending_discard: Option<PendingDiscard>,
    pub(crate) selected: HashSet<GitChangeKey>,
    pub(crate) selection_anchor: Option<GitChangeKey>,
    /// Repository root targeted by the most recent right-click in the Git Changes list.
    pub(crate) context_menu_repo: Option<PathBuf>,
    pub(super) diff_mode: DiffMode,
    /// Widths the diff preview header measured, for its overflow menu. Kept across diffs so a
    /// new diff in a narrow pane does not flash all its buttons first.
    pub(crate) diff_header: std::rc::Rc<std::cell::RefCell<DiffHeaderMeasure>>,
}

impl GitWorkspaceState {
    pub(super) fn new(commit_input: Entity<TextareaState>) -> Self {
        Self {
            repo: None,
            untrusted: None,
            discover_epoch: 0,
            summary: None,
            read_failure: None,
            branches: Vec::new(),
            submodules: Vec::new(),
            worktree: git_worktree::GitWorktreeState::default(),
            queue: git_queue::GitOpQueue::default(),
            file_changes: git_ops::FileChangeRefresh::default(),
            pending_commits: git_pending_commit::PendingCommits::default(),
            operation_status: None,
            remote_cancel: None,
            identity: None,
            history: std::sync::Arc::default(),
            stashes: std::sync::Arc::default(),
            section: GitPanelSection::default(),
            collapse: GitPanelCollapseState::default(),
            commit_input,
            commit_history_nav: HashMap::new(),
            ai_commit_gen: AiCommitGenState::Idle,
            ai_commit_gen_repo: None,
            pending_ai_commit_text: None,
            active_diff: None,
            conflict_to_show: None,
            change_to_show: None,
            diff_request: DiffRequestGate::default(),
            pending_discard: None,
            selected: HashSet::new(),
            selection_anchor: None,
            context_menu_repo: None,
            diff_mode: DiffMode::Unified,
            diff_header: std::rc::Rc::default(),
        }
    }

    /// Stops a running network operation (its result is discarded) so no `git` process outlives
    /// the project or window it was started for.
    fn cancel_remote_operation(&mut self) {
        if let Some(token) = self.remote_cancel.take() {
            token.cancel();
        }
    }

    /// Clears the active diff view and invalidates any in-flight diff request.
    pub(crate) fn clear_active_diff(&mut self) {
        self.diff_request.invalidate();
        self.active_diff = None;
    }

    /// Forgets the repository's status, history and pending operations before discovery.
    pub(super) fn clear_repository(&mut self) {
        self.summary = None;
        self.read_failure = None;
        self.branches.clear();
        self.submodules.clear();
        self.commit_history_nav.clear();
        self.context_menu_repo = None;
        self.collapse = GitPanelCollapseState::default();
        self.queue.clear();
        self.pending_commits.clear();
        self.diff_request.invalidate();
        self.operation_status = None;
        self.cancel_remote_operation();
        self.identity = None;
        self.history = std::sync::Arc::default();
        self.stashes = std::sync::Arc::default();
    }
}

impl Drop for GitWorkspaceState {
    fn drop(&mut self) {
        self.cancel_remote_operation();
    }
}

pub(crate) struct SearchWorkspaceState {
    pub(crate) inputs: ProjectSearchInputs,
    pub(super) task: Option<Task<()>>,
    pub(crate) project_filter_input: Entity<InputState>,
    pub(super) _project_filter_sub: Subscription,
    pub(crate) prefs: search::ProjectSearchPrefs,
    pub(crate) results: Option<Result<TextSearchResult, String>>,
    /// Why the query is not a valid regex, shown under the query field instead of results.
    pub(crate) pattern_error: Option<String>,
    /// Index into the current Project Search hit list highlighted after a click.
    pub(crate) selected_hit: Option<usize>,
    /// Replacement text confirmation for Project Search → Replace All.
    pub(crate) pending_replace: Option<String>,
    /// Files the last Replace All could not change, shown until dismissed or the next replace.
    pub(crate) replace_failures: Option<search::ReplaceFailures>,
    /// Find in File ↑/↓ history of the project, shared by every file's find bar.
    pub(crate) file_find_history: crate::file_find::FileFindHistory,
    /// Cached off-thread `Path::is_dir` status for saved projects shown in the Projects panel.
    pub(crate) project_exists: HashMap<PathBuf, bool>,
}

pub(crate) struct ExplorerWorkspaceState {
    pub(crate) focus_handle: FocusHandle,
    pub(crate) scroll: UniformListScrollHandle,
    pub(crate) tree: Option<ExplorerTree>,
    pub(crate) visible_rows: explorer::ExplorerState,
    pub(crate) quick_open_files: std::sync::Arc<Vec<ProjectFile>>,
    pub(super) quick_open_unlisted: quick_open_index::UnlistedFiles,
    pub(super) quick_open_index_task: Option<Task<()>>,
    pub(super) quick_open_index_dirty: bool,
    pub(crate) expanded_dirs: HashSet<PathBuf>,
    pub(crate) selected_tree_paths: HashSet<PathBuf>,
    pub(crate) selection_anchor: Option<PathBuf>,
    pub(crate) focused_tree_path: Option<PathBuf>,
    pub(super) file_clipboard: Vec<PathBuf>,
    /// Paths targeted by the latest Explorer / tab context menu for Copy Path actions.
    pub(super) path_copy_targets: Vec<PathBuf>,
    /// File shown in the system file manager by Reveal in Finder from the latest context menu.
    pub(super) reveal_target: Option<PathBuf>,
    /// Working directory for the latest Open in External/Integrated Terminal action.
    pub(super) launch_terminal_cwd: Option<PathBuf>,
    pub(super) undo_stack: Vec<SidebarUndoOp>,
    pub(super) redo_stack: Vec<SidebarUndoOp>,
    pub(super) watcher: Option<ProjectWatcher>,
    pub(super) watcher_task: Option<Task<()>>,
    /// Polls the open tabs for outside changes in a window without a project; `None` while no
    /// tab has a path (`projectless_probe`).
    pub(super) projectless_probe_task: Option<Task<()>>,
    /// Records watcher changes into Local History while the setting is on.
    pub(super) history_recording: Option<Task<()>>,
    /// Memoized `canonicalize` for Explorer reveal and Git repository lookup.
    pub(crate) canonical_paths: super::canonical_paths::CanonicalPathCache,
    /// Off-thread mtime/size probe for open tabs outside the project tree.
    pub(super) external_open_probe: super::external_probe::ExternalOpenProbe,
    /// `(byte_len, mtime)` recorded immediately after our own saves to ignore watcher echo reloads.
    pub(super) recent_save_stamps: HashMap<PathBuf, (u64, std::time::SystemTime)>,
    /// Cached `.editorconfig` files and the resolved properties of open documents.
    pub(super) editorconfig: super::editorconfig::EditorConfigState,
    /// User and project snippets, loaded on the first completion request.
    pub(crate) snippets: crate::snippets::SnippetLibraryHandle,
    /// SSH connection of a remote project; empty for local projects.
    pub(crate) remote: super::remote_project::RemoteProjectState,
    /// The project of another computer this window shows, for good ([`super::away`]). There is no
    /// `tree` then.
    pub(crate) away: Option<PathBuf>,
}

impl ExplorerWorkspaceState {
    /// Root of the open project, if any.
    pub(crate) fn root_path(&self) -> Option<&std::path::Path> {
        self.tree.as_ref().map(|tree| tree.root_path.as_path())
    }

    /// Stops the system's file events, which arrive in real time, for render counts.
    #[cfg(test)]
    pub(crate) fn drop_watcher_for_perf(&mut self) {
        self.watcher = None;
    }
}

impl ModalWorkspaceState {
    /// The state of the Settings window while it is open.
    pub(crate) fn settings(&self) -> Option<&SettingsModalState> {
        match &self.active {
            Some(ActiveModal::Settings(settings)) => Some(settings),
            _ => None,
        }
    }

    /// Mutable counterpart of [`Self::settings`].
    pub(crate) fn settings_mut(&mut self) -> Option<&mut SettingsModalState> {
        match &mut self.active {
            Some(ActiveModal::Settings(settings)) => Some(settings),
            _ => None,
        }
    }
}

pub(crate) struct ModalWorkspaceState {
    /// Missing language packs this window no longer offers.
    pub(crate) language_prompts: super::language_prompt::LanguagePrompts,
    pub(crate) pending_close: Option<DocumentId>,
    pub(crate) active: Option<ActiveModal>,
    pub(crate) explorer_prompt: Option<ExplorerPrompt>,
    pub(crate) pending_delete: Vec<PathBuf>,
    /// Saved tasks of the active project for the Run Task picker and Settings → Tasks.
    pub(crate) tasks: Entity<crate::tasks::ProjectTasks>,
    /// TODO Explorer scan, only while a `!` query is open in Quick Open.
    pub(crate) todo_explorer: crate::todo_explorer::TodoExplorerState,
    /// Active corner notice summarizing imported chats with Show & Undo.
    pub(crate) import_notice: Option<crate::import_chats::ImportToastState>,
    /// Project whose archive should open once `finish_open_project` completes.
    pub(crate) open_archive_for_project: Option<PathBuf>,
}

impl ModalWorkspaceState {
    /// Drops prompts of the previous project and starts reading the new project's environments.
    pub(super) fn reset_for_project(&mut self, root: &std::path::Path, cx: &mut creso_kit::App) {
        self.explorer_prompt = None;
        self.pending_delete.clear();
        crate::environments::load_project_environments(root, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::DiffRequestGate;

    #[test]
    fn newer_diff_request_drops_earlier_in_flight_request() {
        let mut gate = DiffRequestGate::default();
        let req_a = gate.begin();
        assert!(gate.is_current(req_a));

        let req_b = gate.begin();
        assert!(!gate.is_current(req_a));
        assert!(gate.is_current(req_b));
    }

    #[test]
    fn closing_diff_or_navigating_drops_in_flight_request() {
        let mut gate = DiffRequestGate::default();
        let req = gate.begin();
        assert!(gate.is_current(req));

        gate.invalidate();
        assert!(!gate.is_current(req));
    }
}
