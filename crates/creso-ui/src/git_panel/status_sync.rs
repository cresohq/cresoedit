//! Bottom status-bar Sync / Publish button model & renderer matching VS Code / Cursor `SyncStatusBar`.

use creso_git::RepoSummary;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme, Disableable as _, Sizable as _};
use gpui_kit::{
    Context, Div, InteractiveElement, ParentElement, StatefulInteractiveElement, Styled, div,
};

use super::{GitOperationStatus, SidebarTab};
use crate::workspace::CresoWorkspace;

/// Action executed when clicking the status-bar Sync button.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StatusBarSyncAction {
    /// Pull and push commits with the configured upstream.
    Sync,
    /// Publish the local branch (`git push -u`).
    Publish,
}

/// View model for the clickable Sync / Publish button rendered next to the branch in the status bar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StatusBarSyncModel {
    pub(crate) label: String,
    pub(crate) tooltip: String,
    pub(crate) action: StatusBarSyncAction,
    pub(crate) highlighted: bool,
    pub(crate) disabled: bool,
}

/// Computes the label, tooltip, and click action for the bottom status-bar Sync button.
///
/// Mirrors VS Code / Cursor's `SyncStatusBar`:
/// - Detached HEAD: hidden (`None`).
/// - Branch without upstream: `☁↑` (`Publish Branch "<branch>"`), clicking publishes the branch.
/// - Branch with upstream: `↻` (or `↻ {behind}↓ {ahead}↑` whenever ahead or behind > 0), clicking
///   triggers Sync.
///
/// `syncing` is `true` only while an actual remote sync/publish/push/pull operation is running;
/// `busy` disables the button during any other local Git operation without falsely replacing the
/// label with `"Publishing…"` or `"Syncing…"`.
#[must_use]
pub(crate) fn status_bar_sync_model(
    summary: &RepoSummary,
    syncing: bool,
    busy: bool,
) -> Option<StatusBarSyncModel> {
    if summary.detached || summary.branch.trim().is_empty() {
        return None;
    }
    let blocked = summary.in_merge || summary.in_rebase || !summary.conflicted.is_empty();

    let Some(upstream) = summary.upstream.as_deref() else {
        return Some(StatusBarSyncModel {
            label: if syncing {
                String::from("Publishing…")
            } else {
                String::from("☁↑")
            },
            tooltip: if syncing {
                format!("Publishing Branch “{}”…", summary.branch)
            } else {
                format!("Publish Branch “{}”", summary.branch)
            },
            action: StatusBarSyncAction::Publish,
            highlighted: true,
            disabled: syncing || busy || blocked,
        });
    };

    let has_delta = summary.ahead > 0 || summary.behind > 0;
    let label = if syncing {
        if has_delta {
            format!("{}↓ {}↑", summary.behind, summary.ahead)
        } else {
            String::from("Syncing…")
        }
    } else if has_delta {
        format!("↻ {}↓ {}↑", summary.behind, summary.ahead)
    } else {
        String::from("↻")
    };

    let tooltip = if syncing {
        String::from("Synchronizing Changes…")
    } else {
        sync_tooltip(upstream, summary.behind, summary.ahead)
    };

    Some(StatusBarSyncModel {
        label,
        tooltip,
        action: StatusBarSyncAction::Sync,
        highlighted: has_delta,
        disabled: syncing || busy || blocked,
    })
}

/// Formats the VS Code / Cursor-style tooltip describing incoming/outgoing commit counts.
#[must_use]
pub(crate) fn sync_tooltip(upstream: &str, behind: u32, ahead: u32) -> String {
    match (behind, ahead) {
        (0, 0) => String::from("Synchronize Changes"),
        (b, 0) => {
            let noun = if b == 1 { "commit" } else { "commits" };
            format!("Pull {b} {noun} from {upstream}")
        }
        (0, a) => {
            let noun = if a == 1 { "commit" } else { "commits" };
            format!("Push {a} {noun} to {upstream}")
        }
        (b, a) => format!("Pull {b} and push {a} commits between {upstream}"),
    }
}

impl CresoWorkspace {
    /// Renders the Git branch pill, clickable Sync / Publish button, and changes badge in the status bar.
    pub(crate) fn render_status_git_badges(&self, cx: &Context<'_, Self>) -> Option<Div> {
        let summary = self.git.summary.as_ref()?;
        let root_repo_root = self.root_git_repo_root()?;
        let theme = cx.theme();
        let active_text = theme.foreground;
        let hover_surface = theme.secondary_hover;
        let warning_color = theme.warning;
        let change_count = self.total_git_changes();
        let syncing = self
            .git
            .operation_status
            .as_ref()
            .is_some_and(GitOperationStatus::is_remote_running);
        let busy = self
            .git
            .operation_status
            .as_ref()
            .is_some_and(GitOperationStatus::is_busy);

        let mut row = div().flex().flex_row().items_center().gap_1().child(
            div()
                .id("status-git-branch")
                .px_1p5()
                .rounded_sm()
                .cursor_pointer()
                .text_color(active_text)
                .hover(move |s| s.bg(hover_surface))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.open_branch_switcher(window, cx);
                }))
                .child(format!("⎇ {}", summary.branch)),
        );

        if self.config.git.enable_status_bar_sync
            && let Some(sync_btn) = status_bar_sync_model(summary, syncing, busy)
        {
            row = row.child(
                Button::new("status-git-sync")
                    .xsmall()
                    .ghost()
                    .compact()
                    .loading(syncing)
                    .disabled(sync_btn.disabled)
                    .label(sync_btn.label)
                    .tooltip(sync_btn.tooltip)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.trigger_git_sync(root_repo_root.clone(), None, false, window, cx);
                    })),
            );
        }

        if change_count > 0 {
            row = row.child(
                div()
                    .id("status-git-changes")
                    .px_1()
                    .rounded_sm()
                    .cursor_pointer()
                    .text_color(warning_color)
                    .hover(move |s| s.bg(hover_surface))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.config.sidebar_visible = true;
                        this.sidebar_tab = SidebarTab::Git;
                        this.refresh_git_async(window, cx);
                        cx.notify();
                    }))
                    .child(format!("±{change_count}")),
            );
        }

        Some(row)
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use creso_git::RepoSummary;

    use super::{StatusBarSyncAction, status_bar_sync_model, sync_tooltip};

    fn summary(upstream: Option<&str>, behind: u32, ahead: u32) -> RepoSummary {
        RepoSummary {
            repo_root: PathBuf::new(),
            branch: String::from("main"),
            detached: false,
            upstream: upstream.map(str::to_owned),
            ahead,
            behind,
            staged: Vec::new(),
            unstaged: Vec::new(),
            untracked: Vec::new(),
            conflicted: Vec::new(),
            in_merge: false,
            in_rebase: false,
        }
    }

    #[test]
    fn hides_button_on_detached_head() {
        let mut s = summary(Some("origin/main"), 1, 2);
        s.detached = true;
        assert!(status_bar_sync_model(&s, false, false).is_none());
    }

    #[test]
    fn shows_publish_button_without_upstream() {
        let s = summary(None, 0, 0);
        let model = status_bar_sync_model(&s, false, false);
        assert!(matches!(
            model,
            Some(m) if m.action == StatusBarSyncAction::Publish
                && m.label == "☁↑"
                && !m.disabled
                && m.tooltip.contains("Publish Branch")
        ));

        // Local busy operations must NOT falsely display "Publishing…" when no publish is running.
        let local_busy = status_bar_sync_model(&s, false, true);
        assert!(matches!(
            local_busy,
            Some(m) if m.action == StatusBarSyncAction::Publish
                && m.label == "☁↑"
                && m.disabled
        ));

        let publishing = status_bar_sync_model(&s, true, true);
        assert!(matches!(
            publishing,
            Some(m) if m.label == "Publishing…" && m.disabled
        ));
    }

    #[test]
    fn formats_ahead_behind_arrows_and_tooltips_like_cursor() {
        let clean = summary(Some("origin/main"), 0, 0);
        let clean_model = status_bar_sync_model(&clean, false, false);
        assert!(matches!(
            clean_model,
            Some(m) if m.label == "↻" && !m.highlighted && m.tooltip == "Synchronize Changes"
        ));

        let diverged = summary(Some("origin/main"), 2, 3);
        let div_model = status_bar_sync_model(&diverged, false, false);
        assert!(matches!(
            div_model,
            Some(m) if m.label == "↻ 2↓ 3↑"
                && m.highlighted
                && m.action == StatusBarSyncAction::Sync
                && m.tooltip == "Pull 2 and push 3 commits between origin/main"
        ));

        assert_eq!(
            sync_tooltip("origin/main", 1, 0),
            "Pull 1 commit from origin/main"
        );
        assert_eq!(
            sync_tooltip("origin/main", 0, 1),
            "Push 1 commit to origin/main"
        );
    }
}
