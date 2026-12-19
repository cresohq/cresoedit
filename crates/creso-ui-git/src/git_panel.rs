//! Native GPUI Git sidebar panel and GPU-accelerated Split/Unified Diff viewer.

mod changes;
mod commit;
pub mod diff_header;
pub mod diff_view;
pub mod force_push;
mod header;
mod history;
pub mod host;
pub mod model;
pub mod status_sync;
pub mod submodules;
mod view;

pub use view::GitPanelView;

use std::path::PathBuf;
use std::sync::Arc;

use creso_core::GitSettings;
use creso_git::{
    DiffHunk, FetchOptions, ForcePushMode, GitError, GitRepo, PullOptions, PushOptions,
    RepoSummary, SyncOptions,
};
use creso_ui_shared::render_span;
use gpui_kit::component::{ActiveTheme, diff::DiffState, tooltip::Tooltip};
use gpui_kit::{
    App, AppContext as _, Div, Entity, FontWeight, Image, InteractiveElement, ParentElement,
    SharedString, StatefulInteractiveElement, Styled, Subscription, div,
    prelude::FluentBuilder as _, px,
};

use self::model::GitRepoModel;
use self::submodules::DraggedGitRepoSection;
use self::view::GitPanelCx;
use creso_ui_shared::drag::DragBadgeView;
use host::GitPanelAction;

/// Sub-view inside the Git sidebar (Changes vs History graph).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GitPanelSection {
    /// Staged / unstaged file list and commit box.
    #[default]
    Changes,
    /// Commit graph / history list.
    History,
}

/// Collapsible section toggles persisted in memory for the Git sidebar.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct GitPanelCollapseState {
    /// Collapse the primary repository section when multiple repos (root + submodules) are shown.
    pub root_collapsed: bool,
    /// Collapse the bottom `STASHES (n)` drawer down to a single footer bar.
    pub stashes_collapsed: bool,
    /// Collapse the inline `SUBMODULES (n)` group inside the Changes list.
    pub submodules_collapsed: bool,
}

/// Active view mode inside the sidebar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SidebarTab {
    /// Project file tree explorer.
    #[default]
    Files,
    /// Project-wide full-text search.
    Search,
    /// Saved project folders manager.
    Projects,
    /// Git source control changes & commit panel.
    Git,
    /// Symbols of the active file.
    Outline,
    /// Installed extension packages.
    Extensions,
    /// The selected extension's contributed sidebar.
    Extension,
}

impl SidebarTab {
    /// The tab to show instead of `self`: Files when `self` is the Outline and the
    /// "Outline in sidebar" setting is off, otherwise `self`.
    #[must_use]
    pub const fn available(self, outline_sidebar: bool) -> Self {
        match self {
            Self::Outline if !outline_sidebar => Self::Files,
            tab => tab,
        }
    }
}

/// Before/after raster images shown instead of a textual unified diff.
#[derive(Debug, Clone)]
pub struct ActiveImageDiff {
    /// Previous revision (`HEAD` / index). Absent when the image was added.
    pub old: Option<Arc<Image>>,
    /// New revision (index / working tree). Absent when the image was deleted.
    pub new: Option<Arc<Image>>,
}

/// Active native diff viewer opened in the center workspace pane.
#[derive(Debug)]
pub struct ActiveDiffView {
    /// Canonical root of the repository (primary or submodule) this diff belongs to.
    pub repo_root: PathBuf,
    pub rel_path: String,
    pub staged: bool,
    pub untracked: bool,
    /// `true` when this view shows conflict markers (`DiffFile::parse_conflicts`).
    pub is_conflict: bool,
    /// When set, this pane shows a historical commit (`git show`) rather than WT/index.
    pub commit_rev: Option<String>,
    /// Fingerprint of the patch, conflict text, or image bytes currently shown (for live refresh).
    pub content_fingerprint: u64,
    /// Parsed unified-diff hunks for stage/unstage/discard (empty for conflicts/commits/images).
    pub hunks: Vec<DiffHunk>,
    /// Encoding the file's text was decoded in; staged hunks and resolved conflicts are encoded
    /// back in it.
    pub encoding: creso_core::TextEncoding,
    /// Text / conflict diff state. Absent when [`Self::image`] is set.
    pub state: Option<Entity<DiffState>>,
    /// Raster image comparison pane (added / modified / deleted).
    pub image: Option<ActiveImageDiff>,
    /// Keeps conflict-resolution subscription alive while the view is open.
    pub conflict_subscription: Option<Subscription>,
}

/// Pending discard confirmation target inside the Git sidebar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingDiscard {
    /// One or more files to discard / delete after confirmation.
    pub items: Vec<(String, bool)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GitRemoteOperation {
    Fetch { all: bool, prune: bool },
    Pull { rebase: Option<bool> },
    Push { force: ForcePushMode },
    Sync { rebase_override: Option<bool> },
    Publish,
}

impl GitRemoteOperation {
    pub const fn progress(self) -> &'static str {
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

    pub const fn success(self) -> &'static str {
        match self {
            Self::Fetch { .. } => "Fetch complete",
            Self::Pull { .. } => "Pull complete",
            Self::Push { .. } => "Push complete",
            Self::Sync { .. } => "Sync complete",
            Self::Publish => "Branch published",
        }
    }

    /// Runs the selected network operation against the repository.
    ///
    /// # Errors
    ///
    /// Returns an error when the repository operation fails.
    pub fn run(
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GitOperationStatus {
    /// Queued behind an in-flight background Git refresh.
    Queued(&'static str),
    /// Actively executing a Git command.
    Running {
        message: &'static str,
        /// `true` only for remote network operations (Sync / Publish / Push / Pull / Fetch).
        is_remote: bool,
    },
    /// The last operation succeeded with this message. Failures leave no status behind: they
    /// are shown in the Git error modal instead.
    Finished(String),
    /// The user cancelled a network operation and its `git` process was stopped.
    Cancelled,
}

impl GitOperationStatus {
    pub const fn running_local(message: &'static str) -> Self {
        Self::Running {
            message,
            is_remote: false,
        }
    }

    pub const fn running_remote(message: &'static str) -> Self {
        Self::Running {
            message,
            is_remote: true,
        }
    }

    pub const fn is_running(&self) -> bool {
        matches!(self, Self::Running { .. })
    }

    pub const fn is_busy(&self) -> bool {
        matches!(self, Self::Queued(_) | Self::Running { .. })
    }

    pub const fn is_remote_running(&self) -> bool {
        matches!(
            self,
            Self::Running {
                is_remote: true,
                ..
            }
        )
    }

    pub const fn is_queued(&self) -> bool {
        matches!(self, Self::Queued(_))
    }

    /// The notice shown under the branch header: progress while queued or running, and
    /// `Cancelled` after the user stopped an operation. `None` once it finished.
    pub const fn panel_notice(&self) -> Option<&'static str> {
        match self {
            Self::Queued(message) | Self::Running { message, .. } => Some(message),
            Self::Cancelled => Some("Cancelled"),
            Self::Finished(_) => None,
        }
    }
}

/// Progress of a background AI commit-message request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AiCommitGenState {
    /// No request in flight.
    #[default]
    Idle,
    /// Collecting the staged/unstaged diff on a background thread.
    CollectingDiff,
    /// Ephemeral agent session is writing the message.
    Running(creso_agents::LocalSessionId),
}

impl AiCommitGenState {
    pub const fn is_busy(self) -> bool {
        !matches!(self, Self::Idle)
    }

    pub const fn session_id(self) -> Option<creso_agents::LocalSessionId> {
        match self {
            Self::Running(id) => Some(id),
            Self::Idle | Self::CollectingDiff => None,
        }
    }
}

/// Stable key for multi-select in the Changes list.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct GitChangeKey {
    pub path: String,
    pub bucket: ChangeBucket,
}

/// Group category for rendering status rows cleanly.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ChangeBucket {
    Conflicted,
    Staged,
    Unstaged,
    Untracked,
}

impl ChangeBucket {
    /// Only files shown under this header. Submodules have their own group.
    pub fn stage_paths(self, summary: &RepoSummary) -> Vec<String> {
        let entries = match self {
            Self::Unstaged => &summary.unstaged,
            Self::Untracked => &summary.untracked,
            Self::Staged | Self::Conflicted => return Vec::new(),
        };
        entries
            .iter()
            .filter(|entry| !entry.is_submodule)
            .map(|entry| entry.path.clone())
            .collect()
    }
}

impl GitPanelCx<'_> {
    fn render_git_panel(&self, cx: &App) -> Div {
        render_span!("render_git_panel");
        let theme = cx.theme();
        let muted_color = theme.muted_foreground;

        let views = self.model.shown_repos(cx);
        let content = views.first().map_or_else(
            || {
                div().flex().flex_col().flex_1().gap_2().child(
                    div()
                        .text_xs()
                        .text_color(muted_color)
                        .child(if self.model.has_project {
                            SharedString::from("No Git repository in this project folder.")
                        } else {
                            creso_ui_shared::actions::shortcut_text(
                                "Open a project with {open_folder} or drag in a folder to use Git.",
                            )
                        }),
                )
            },
            |first| {
                if views.len() == 1 {
                    self.render_git_repo_body(first, false, cx)
                } else {
                    let mut stack = div()
                        .id("git-multi-repo-scroll")
                        .flex()
                        .flex_col()
                        .size_full()
                        .overflow_y_scroll()
                        .gap_3();

                    let total = views.len();
                    for (idx, view) in views.iter().enumerate() {
                        stack = stack.child(self.render_git_repo_section(view, idx, total, cx));
                    }

                    div().flex_1().min_h(px(0.0)).w_full().child(stack)
                }
            },
        );

        // Track `sidebar_focus_handle` on the mounted Git panel so NativeMenu actions
        // (`Discard…`, `Stage`, `Unstage`, `Ours`, `Theirs`, `Open`) always route up to the
        // workspace root instead of dispatching on an unmounted handle.
        div()
            .track_focus(&self.model.focus_handle)
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.0))
            .w_full()
            .child(content)
    }

    fn render_git_repo_section(
        &self,
        view: &GitRepoModel,
        index: usize,
        total: usize,
        cx: &App,
    ) -> Div {
        let theme = cx.theme();
        let fg = theme.foreground;
        let muted = theme.muted_foreground;
        let hover = theme.sidebar_accent;
        let border = theme.border;
        let drop_bg = theme.primary.opacity(0.10);
        let drop_border = theme.primary;
        let chevron = if view.collapse.root_collapsed {
            "▸"
        } else {
            "▾"
        };
        let slot = view.ui_slot;
        let root_toggle = view.root();
        let key_drop = view.repo_key.clone();
        let hover_group: SharedString = format!("git-repo-section-{slot}").into();
        let drag_payload = DraggedGitRepoSection {
            repo_key: view.repo_key.clone(),
            label: view.title.clone(),
        };

        let title_bar = div()
            .id(("git-repo-section-toggle", slot))
            .group(hover_group.clone())
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap_1()
            .px_1p5()
            .py_1()
            .rounded_sm()
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .on_drag(drag_payload, |drag, _, _, cx| {
                cx.new(|_| DragBadgeView::new(drag.label.clone()))
            })
            .on_click(self.listener(move |this, _, window, cx| {
                this.dispatch(
                    GitPanelAction::ToggleGitRepoCollapsed(&root_toggle),
                    window,
                    cx,
                );
            }))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w(px(0.0))
                    .flex_row()
                    .items_center()
                    .gap_1()
                    .child(div().text_xs().text_color(muted).child(chevron))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .truncate()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(fg)
                            .child(view.title.clone()),
                    ),
            )
            .child(self.render_git_repo_section_controls(view, index, total, hover_group, cx));

        let mut section = div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .gap_1p5()
            .rounded_sm()
            .when(index > 0, |s| s.pt_2().border_t_1().border_color(border))
            .drag_over::<DraggedGitRepoSection>(move |style, _, _, _| {
                style.bg(drop_bg).border_t_2().border_color(drop_border)
            })
            .on_drop::<DraggedGitRepoSection>(self.listener(
                move |this, drag: &DraggedGitRepoSection, window, cx| {
                    cx.stop_propagation();
                    this.dispatch(
                        GitPanelAction::ReorderGitRepoSection(&drag.repo_key, &key_drop),
                        window,
                        cx,
                    );
                },
            ))
            .child(title_bar);

        if !view.collapse.root_collapsed {
            section = section.child(self.render_git_repo_body(view, true, cx));
        }

        section
    }

    fn render_git_repo_section_controls(
        &self,
        view: &GitRepoModel,
        index: usize,
        total: usize,
        hover_group: SharedString,
        cx: &App,
    ) -> Div {
        let theme = cx.theme();
        let fg = theme.foreground;
        let muted = theme.muted_foreground;
        let slot = view.ui_slot;
        let changes = view.summary.total_changes();
        let root_open = view.root();
        let key_up = view.repo_key.clone();
        let key_down = view.repo_key.clone();
        let group_up = hover_group.clone();
        let group_down = hover_group;

        let mut right = div()
            .flex()
            .flex_shrink_0()
            .flex_row()
            .items_center()
            .gap_1();

        if index > 0 {
            right = right.child(
                div()
                    .id(("git-repo-move-up", slot))
                    .invisible()
                    .group_hover(group_up, Styled::visible)
                    .px_0p5()
                    .rounded_sm()
                    .text_xs()
                    .text_color(muted)
                    .cursor_pointer()
                    .hover(move |s| s.text_color(fg))
                    .tooltip(|window, cx| Tooltip::new("Move section up").build(window, cx))
                    .on_click(self.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.dispatch(GitPanelAction::MoveGitRepoSection(&key_up, -1), window, cx);
                    }))
                    .child("↑"),
            );
        }

        if index + 1 < total {
            right = right.child(
                div()
                    .id(("git-repo-move-down", slot))
                    .invisible()
                    .group_hover(group_down, Styled::visible)
                    .px_0p5()
                    .rounded_sm()
                    .text_xs()
                    .text_color(muted)
                    .cursor_pointer()
                    .hover(move |s| s.text_color(fg))
                    .tooltip(|window, cx| Tooltip::new("Move section down").build(window, cx))
                    .on_click(self.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.dispatch(GitPanelAction::MoveGitRepoSection(&key_down, 1), window, cx);
                    }))
                    .child("↓"),
            );
        }

        if view.is_submodule {
            right = right.child(
                div()
                    .id(("git-repo-open-folder", slot))
                    .px_1()
                    .rounded_sm()
                    .text_xs()
                    .text_color(muted)
                    .cursor_pointer()
                    .hover(move |s| s.text_color(fg))
                    .on_click(self.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.dispatch(
                            GitPanelAction::RevealFolderInExplorer(&root_open),
                            window,
                            cx,
                        );
                    }))
                    .child("Open"),
            );
        }

        if changes > 0 {
            right = right.child(
                div()
                    .text_xs()
                    .text_color(theme.warning)
                    .child(format!("{changes}")),
            );
        }

        right
    }

    fn render_git_repo_body(&self, view: &GitRepoModel, multi_repo: bool, cx: &App) -> Div {
        let mut panel = div()
            .flex()
            .flex_col()
            .gap_2()
            .when(!multi_repo, |d| d.flex_1().min_h(px(0.0)))
            .child(self.render_git_header(view, cx));

        match view.section {
            GitPanelSection::Changes => {
                if let Some(banner) = self.render_git_operation_banner(view, cx) {
                    panel = panel.child(banner);
                }
                panel = panel.children(self.render_conflict_review(view, cx));
                panel = panel.child(self.render_git_commit_box(view));
                if let Some(confirm) = self.render_discard_confirm(view, cx) {
                    panel = panel.child(confirm);
                }
                panel = panel.child(self.render_git_changes_scroll(view, multi_repo, cx));
                if !view.stashes.is_empty() {
                    panel = panel.child(self.render_git_stash_list(view, cx));
                }
                panel
            }
            GitPanelSection::History => panel.child(self.render_git_history(view, multi_repo, cx)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{GitOperationStatus, SidebarTab};

    #[test]
    fn panel_notice_shows_progress_and_cancel_only() {
        assert_eq!(
            GitOperationStatus::Queued("Waiting for Git…").panel_notice(),
            Some("Waiting for Git…")
        );
        assert_eq!(
            GitOperationStatus::running_remote("Pushing…").panel_notice(),
            Some("Pushing…")
        );
        assert_eq!(
            GitOperationStatus::running_local("Creating commit…").panel_notice(),
            Some("Creating commit…")
        );
        assert_eq!(
            GitOperationStatus::Cancelled.panel_notice(),
            Some("Cancelled")
        );
        assert_eq!(
            GitOperationStatus::Finished(String::from("Pushed")).panel_notice(),
            None
        );
    }

    #[test]
    fn a_turned_off_outline_falls_back_to_files() {
        assert_eq!(SidebarTab::Outline.available(false), SidebarTab::Files);
        assert_eq!(SidebarTab::Outline.available(true), SidebarTab::Outline);
    }

    #[test]
    fn other_tabs_stay_whatever_the_outline_setting() {
        for tab in [
            SidebarTab::Files,
            SidebarTab::Search,
            SidebarTab::Projects,
            SidebarTab::Git,
            SidebarTab::Extensions,
            SidebarTab::Extension,
        ] {
            assert_eq!(tab.available(false), tab);
            assert_eq!(tab.available(true), tab);
        }
    }
}
