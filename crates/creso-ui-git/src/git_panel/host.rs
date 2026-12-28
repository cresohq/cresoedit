//! Event bridge from the retained Git panel to its host.
use std::{
    path::{Path, PathBuf},
    rc::Rc,
};

use creso_core::PostCommitCommand;
use creso_git::{StashEntry, StashOptions};
use creso_kit::{App, ClickEvent, Pixels, Point, Window};

use super::{GitChangeKey, GitPanelSection, GitRemoteOperation};

/// Commands emitted by the panel's controls.
#[derive(Debug)]
pub enum GitPanelAction<'a> {
    CancelGitRemoteOperation(&'a Path),
    ConfirmGitDiscard(PathBuf),
    ConfirmGitStashDrop(PathBuf, StashEntry),
    AbortOperation(PathBuf),
    Amend(PathBuf),
    CheckoutOurs(PathBuf, String),
    CheckoutTheirs(PathBuf, String),
    CommitWithPost(PathBuf, PostCommitCommand),
    ContinueMerge(PathBuf),
    ContinueRebase(PathBuf),
    GenerateCommitMessage(PathBuf),
    OpenCommit(PathBuf, String, String),
    OpenConflict(PathBuf, String),
    RequestDiscardRow(&'a Path, &'a GitChangeKey),
    StageAll(PathBuf),
    StagePaths(PathBuf, Vec<String>),
    StashApply(PathBuf, u32),
    StashPop(PathBuf),
    StashPush(PathBuf),
    StashPushOptions(PathBuf, StashOptions),
    ToggleStageRow(PathBuf, &'a GitChangeKey),
    UndoLastCommit(PathBuf, bool),
    UnstageAll(PathBuf),
    HandleGitEntryClick(PathBuf, GitChangeKey, &'a ClickEvent),
    MoveGitRepoSection(&'a str, isize),
    NavigateGitCommitHistory(&'a Path, bool),
    OpenBranchSwitcherForRepo(PathBuf),
    OpenCreateBranch(PathBuf, Option<String>),
    OpenCreateBranchFromPicker(PathBuf),
    OpenGitChangesContextMenu(&'a Path, &'a GitChangeKey, Point<Pixels>),
    OpenGitFileInEditor(&'a Path, &'a str),
    OpenMergePicker(PathBuf),
    RefreshGit,
    ReorderGitRepoSection(&'a str, &'a str),
    RevealFolderInExplorer(&'a Path),
    RunGitRemote(PathBuf, GitRemoteOperation),
    ToggleGitRepoCollapsed(&'a Path),
    ToggleGitStashesCollapsed(&'a Path),
    ToggleGitSubmodulesCollapsed(&'a Path),
    ToggleInlineBlame,
    TriggerGitPull(PathBuf, Option<bool>),
    TriggerGitSync(PathBuf, Option<bool>, bool),
    ToggleAutoStash,
    ToggleRebaseWhenSync,
    ToggleEnableSmartCommit,
    ToggleConfirmSync,
    ToggleAllowForcePush,
    CancelDiscard(&'a Path),
    ShowSection(&'a Path, GitPanelSection),
}

type Dispatch = dyn Fn(GitPanelAction<'_>, &mut Window, &mut App) -> bool;

/// Event handler supplied by the workspace when mounting the panel.
#[derive(Clone)]
pub struct GitPanelHost(Rc<Dispatch>);

impl GitPanelHost {
    pub fn new(
        dispatch: impl Fn(GitPanelAction<'_>, &mut Window, &mut App) -> bool + 'static,
    ) -> Self {
        Self(Rc::new(dispatch))
    }

    pub(super) fn dispatch(&self, action: GitPanelAction<'_>, window: &mut Window, cx: &mut App) {
        (self.0)(action, window, cx);
    }

    /// Click handler that dispatches `action`.
    pub(super) fn on_click(
        &self,
        action: impl Fn() -> GitPanelAction<'static> + 'static,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        let host = self.clone();
        move |_, window, cx| host.dispatch(action(), window, cx)
    }

    pub(super) fn try_dispatch(
        &self,
        action: GitPanelAction<'_>,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        (self.0)(action, window, cx)
    }
}

impl std::fmt::Debug for GitPanelHost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GitPanelHost").finish_non_exhaustive()
    }
}
