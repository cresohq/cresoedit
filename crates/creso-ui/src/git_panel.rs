//! Native GPUI Git sidebar panel and GPU-accelerated Split/Unified Diff viewer.

mod changes;
mod commit;
mod diff_view;
mod header;
mod history;

use creso_git::{DiffHunk, GitError, GitRepo, PullMode};
use gpui_kit::component::{ActiveTheme, diff::DiffState};
use gpui_kit::{Context, Div, Entity, ParentElement, Styled, Subscription, div, px};

use crate::workspace::CresoWorkspace;

/// Sub-view inside the Git sidebar (Changes vs History graph).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum GitPanelSection {
    /// Staged / unstaged file list and commit box.
    #[default]
    Changes,
    /// Commit graph / history list.
    History,
}

/// Active view mode inside the sidebar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum SidebarTab {
    /// Project file tree explorer.
    #[default]
    Files,
    /// Project-wide full-text search.
    Search,
    /// Saved project folders manager.
    Projects,
    /// Git source control changes & commit panel.
    Git,
    /// Installed extension packages.
    Extensions,
    /// The selected extension's contributed sidebar.
    Extension,
}

/// Active native diff viewer opened in the center workspace pane.
pub(crate) struct ActiveDiffView {
    pub(crate) rel_path: String,
    pub(crate) staged: bool,
    pub(crate) untracked: bool,
    /// `true` when this view shows conflict markers (`DiffFile::parse_conflicts`).
    pub(crate) is_conflict: bool,
    /// When set, this pane shows a historical commit (`git show`) rather than WT/index.
    pub(crate) commit_rev: Option<String>,
    /// Parsed unified-diff hunks for stage/unstage/discard (empty for conflicts/commits).
    pub(crate) hunks: Vec<DiffHunk>,
    pub(crate) state: Entity<DiffState>,
    /// Keeps conflict-resolution subscription alive while the view is open.
    pub(crate) _subscription: Option<Subscription>,
}

/// Pending discard confirmation target inside the Git sidebar.
#[derive(Debug, Clone)]
pub(crate) struct PendingDiscard {
    /// One or more files to discard / delete after confirmation.
    pub(crate) items: Vec<(String, bool)>,
}

impl PendingDiscard {
    pub(crate) fn single(rel_path: String, untracked: bool) -> Self {
        Self {
            items: vec![(rel_path, untracked)],
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum GitRemoteOperation {
    Fetch,
    Pull(PullMode),
    Push,
    Sync,
    Publish,
}

impl GitRemoteOperation {
    pub(crate) const fn progress(self) -> &'static str {
        match self {
            Self::Fetch => "Fetching…",
            Self::Pull(PullMode::Rebase) => "Pulling with rebase…",
            Self::Pull(_) => "Pulling…",
            Self::Push => "Pushing…",
            Self::Sync => "Synchronizing…",
            Self::Publish => "Publishing branch…",
        }
    }

    pub(crate) const fn success(self) -> &'static str {
        match self {
            Self::Fetch => "Fetch complete",
            Self::Pull(_) => "Pull complete",
            Self::Push => "Push complete",
            Self::Sync => "Sync complete",
            Self::Publish => "Branch published",
        }
    }

    pub(crate) fn run(self, repo: &GitRepo) -> Result<(), GitError> {
        match self {
            Self::Fetch => repo.fetch(),
            Self::Pull(mode) => repo.pull_with(mode).map(|_| ()),
            Self::Push => repo.push().map(|_| ()),
            Self::Sync => repo.sync(),
            Self::Publish => repo.publish(None).map(|_| ()),
        }
    }
}

pub(crate) enum GitOperationStatus {
    Running(&'static str),
    Finished(Result<String, String>),
}

/// Progress of a background AI commit-message request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum AiCommitGenState {
    /// No request in flight.
    #[default]
    Idle,
    /// Collecting the staged/unstaged diff on a background thread.
    CollectingDiff,
    /// Ephemeral agent session is writing the message.
    Running(creso_agents::LocalSessionId),
}

impl AiCommitGenState {
    pub(crate) const fn is_busy(self) -> bool {
        !matches!(self, Self::Idle)
    }

    pub(crate) const fn session_id(self) -> Option<creso_agents::LocalSessionId> {
        match self {
            Self::Running(id) => Some(id),
            Self::Idle | Self::CollectingDiff => None,
        }
    }
}

/// Stable key for multi-select in the Changes list.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct GitChangeKey {
    pub(crate) path: String,
    pub(crate) bucket: ChangeBucket,
}

/// Group category for rendering status rows cleanly.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum ChangeBucket {
    Conflicted,
    Staged,
    Unstaged,
    Untracked,
}

impl CresoWorkspace {
    pub(crate) fn render_git_panel(&self, cx: &Context<'_, Self>) -> Div {
        let theme = cx.theme();
        let muted_color = theme.muted_foreground;

        let Some(summary) = &self.git_summary else {
            return div().flex().flex_col().flex_1().gap_2().child(
                div()
                    .text_xs()
                    .text_color(muted_color)
                    .child(if self.project_index.is_some() {
                        "No Git repository in this project folder."
                    } else {
                        "Open a project with ⌘⇧O or drag in a folder to use Git."
                    }),
            );
        };

        let mut panel = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.0))
            .gap_3()
            .child(self.render_git_header(summary, cx))
            .child(self.render_git_section_tabs(cx));

        match self.git_panel_section {
            GitPanelSection::Changes => {
                if let Some(banner) = Self::render_git_operation_banner(summary, cx) {
                    panel = panel.child(banner);
                }
                panel = panel.children(self.render_conflict_review(summary, cx));
                panel = panel.child(self.render_git_commit_box(summary, cx));
                if let Some(confirm) = self.render_discard_confirm(cx) {
                    panel = panel.child(confirm);
                }
                panel = panel.child(self.render_git_changes_scroll(summary, cx));
                if !self.git_stashes.is_empty() {
                    panel = panel.child(self.render_git_stash_list(cx));
                }
                panel
            }
            GitPanelSection::History => panel.child(self.render_git_history(cx)),
        }
    }
}
