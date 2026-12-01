//! Native GPUI Git sidebar panel and GPU-accelerated Split/Unified Diff viewer.

mod changes;
mod commit;
mod diff_view;
mod header;
mod history;
pub(crate) mod status_sync;

use creso_core::GitSettings;
use creso_git::{
    DiffHunk, FetchOptions, ForcePushMode, GitError, GitRepo, PullOptions, PushOptions, SyncOptions,
};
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

/// Collapsible section toggles persisted in memory for the Git sidebar.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct GitPanelCollapseState {
    /// Collapse the bottom `STASHES (n)` drawer down to a single footer bar.
    pub(crate) stashes_collapsed: bool,
    /// Collapse the inline `SUBMODULES (n)` group inside the Changes list.
    pub(crate) submodules_collapsed: bool,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum GitRemoteOperation {
    Fetch { all: bool, prune: bool },
    Pull { rebase: Option<bool> },
    Push { force: ForcePushMode },
    Sync { rebase_override: Option<bool> },
    Publish,
}

impl GitRemoteOperation {
    pub(crate) const fn progress(self) -> &'static str {
        match self {
            Self::Fetch { .. } => "Fetching…",
            Self::Pull { rebase: Some(true) } => "Pulling with rebase…",
            Self::Pull { .. } => "Pulling…",
            Self::Push {
                force: ForcePushMode::None,
            } => "Pushing…",
            Self::Push { .. } => "Force pushing…",
            Self::Sync { .. } => "Synchronizing…",
            Self::Publish => "Publishing branch…",
        }
    }

    pub(crate) const fn success(self) -> &'static str {
        match self {
            Self::Fetch { .. } => "Fetch complete",
            Self::Pull { .. } => "Pull complete",
            Self::Push { .. } => "Push complete",
            Self::Sync { .. } => "Sync complete",
            Self::Publish => "Branch published",
        }
    }

    pub(crate) fn run(
        self,
        repo: &GitRepo,
        settings: &GitSettings,
        expected_branch: Option<&str>,
    ) -> Result<(), GitError> {
        match self {
            Self::Fetch { all, prune } => repo.fetch_with_options(&FetchOptions {
                all,
                prune: prune || settings.prune_on_fetch,
                remote: None,
            }),
            Self::Pull { rebase } => {
                if settings.fetch_on_pull {
                    repo.fetch_with_options(&FetchOptions {
                        all: true,
                        prune: settings.prune_on_fetch,
                        remote: None,
                    })?;
                }
                repo.pull_with_options(&PullOptions {
                    rebase,
                    auto_stash: settings.auto_stash,
                    tags: settings.pull_tags,
                    remote: None,
                    branch: None,
                })
                .map(|_| ())
            }
            Self::Push { force } => repo
                .push_with_options(&PushOptions {
                    force,
                    set_upstream: false,
                    follow_tags: false,
                    tags: false,
                    remote: None,
                    refspec: None,
                })
                .map(|_| ()),
            Self::Sync { rebase_override } => {
                let rebase = rebase_override.or_else(|| settings.rebase_when_sync.then_some(true));
                repo.sync_with_options(
                    &SyncOptions {
                        rebase,
                        auto_stash: settings.auto_stash,
                        pull_tags: settings.pull_tags,
                        follow_tags: settings.follow_tags_when_sync,
                        fetch_on_pull: settings.fetch_on_pull,
                    },
                    expected_branch,
                )
            }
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
                    .child(if self.project_tree.is_some() {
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
            .gap_2()
            .child(self.render_git_header(summary, cx));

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
