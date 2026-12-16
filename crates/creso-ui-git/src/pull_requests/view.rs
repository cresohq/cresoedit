//! The "Pull requests" view entity: loads PRs through `gh` and runs PR actions.
//!
//! Every `gh` call runs on the background executor and only while the view is open or the user
//! acts. Nothing polls: the list refreshes when the view opens and on the Refresh button.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use creso_agents::ProviderId;

use creso_github::{
    GhCli, GhError, GhStatus, MergeMethod, PullRequestDetail, PullRequestSummary, ReviewAction,
};
use creso_pilot::PilotStore;
use gpui_kit::component::input::TextareaState;
use gpui_kit::{AppContext as _, Context, Entity, Window};

use super::host::{PullRequestHost, PullRequestPatch};
use super::model::PrViewModel;
use creso_ui_shared::gh_status::SharedGhStatus;

/// One PR action with its progress label.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PrAction {
    Comment,
    Approve,
    RequestChanges,
    Merge,
}

impl PrAction {
    const fn progress(self) -> &'static str {
        match self {
            Self::Comment => "Posting comment…",
            Self::Approve => "Approving…",
            Self::RequestChanges => "Requesting changes…",
            Self::Merge => "Merging…",
        }
    }
}

pub struct PullRequestsView {
    pub(super) project: PathBuf,
    pub(super) host: Rc<dyn PullRequestHost>,
    pub(super) model: PrViewModel,
    /// `gh` state as of the last refresh (`None` while checking).
    pub(super) gh: Option<GhStatus>,
    /// Comment / review message.
    pub(super) message: Entity<TextareaState>,
    /// Review chat per PR, reused when "Review with agent" is clicked again.
    pub(super) review_chats: HashMap<u64, (ProviderId, String)>,
}

impl PullRequestsView {
    pub fn new(
        project: PathBuf,
        host: Rc<dyn PullRequestHost>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> Self {
        let message = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(2, 8)
                .placeholder("Comment or review message (Markdown)")
        });
        Self {
            project,
            host,
            model: PrViewModel::default(),
            gh: SharedGhStatus::cached(cx).cloned(),
            message,
            review_chats: HashMap::new(),
        }
    }

    /// Follows the window to another project.
    pub fn set_project(&mut self, project: &Path, cx: &mut Context<'_, Self>) {
        if self.project != project {
            self.project = project.to_path_buf();
            self.model = PrViewModel::default();
            cx.notify();
        }
    }

    /// `true` when the signed-in `gh` account opened the selected PR (GitHub does not allow
    /// approving or requesting changes on your own pull request).
    pub(super) fn selected_pr_is_own(&self) -> bool {
        let Some(GhStatus::Ready {
            account: Some(account),
            ..
        }) = &self.gh
        else {
            return false;
        };
        self.model
            .selected_summary()
            .is_some_and(|pr| pr.author.eq_ignore_ascii_case(account))
    }

    pub(super) fn gh(&self) -> Option<GhCli> {
        let binary = self.gh.as_ref()?.ready_binary()?.to_path_buf();
        Some(GhCli::new(binary, Some(self.project.clone())))
    }

    /// Checks `gh`, then loads the PR list (and the open PR's detail).
    pub fn refresh(&mut self, cx: &mut Context<'_, Self>) {
        let status = SharedGhStatus::refresh(cx);
        let store = PilotStore::for_project(&self.project);
        let merge_method = cx
            .background_executor()
            .spawn(async move { store.merge_method() });
        cx.spawn(async move |this, cx| {
            let status = status.await;
            let merge_method = merge_method.await;
            let _ = this.update(cx, |view, cx| {
                if let Some(method) = merge_method {
                    view.model.merge_method = method;
                }
                view.gh = Some(status);
                view.load_list(cx);
                if let Some(number) = view.model.selected {
                    view.open_pr(number, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn load_list(&mut self, cx: &mut Context<'_, Self>) {
        let Some(gh) = self.gh() else {
            return;
        };
        let generation = self.model.begin_list();
        let project = self.project.clone();
        let task = cx.background_executor().spawn(async move {
            let prs = gh.list_open_prs().map_err(|err| err.to_string());
            // Fix worktrees of PRs that were merged or closed meanwhile are no longer needed.
            if let Ok(prs) = &prs {
                let open: Vec<u64> = prs.iter().map(|pr| pr.number).collect();
                super::fix::prune_fix_worktrees(&project, &open);
            }
            prs
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |view, cx| {
                if view.model.apply_list(generation, result) {
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// Opens a PR's detail and loads its diff.
    pub(super) fn open_pr(&mut self, number: u64, cx: &mut Context<'_, Self>) {
        let Some(gh) = self.gh() else {
            return;
        };
        let generation = self.model.select(number);
        let task = cx.background_executor().spawn(async move {
            let detail: Result<PullRequestDetail, GhError> = gh.pr_detail(number);
            detail
                .map(|detail| (detail, gh.pr_diff(number).ok()))
                .map_err(|err| err.to_string())
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |view, cx| {
                if view.model.apply_detail(generation, result) {
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn back_to_list(&mut self, cx: &mut Context<'_, Self>) {
        self.model.deselect();
        cx.notify();
    }

    pub(super) fn set_merge_method(&mut self, method: MergeMethod, cx: &mut Context<'_, Self>) {
        if self.model.merge_method != method {
            self.model.merge_method = method;
            cx.notify();
        }
    }

    pub(super) fn toggle_delete_branch(&mut self, cx: &mut Context<'_, Self>) {
        self.model.delete_branch = !self.model.delete_branch;
        cx.notify();
    }

    /// Runs a comment, review, or merge on the selected PR.
    pub(super) fn run_action(
        &mut self,
        action: PrAction,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) {
        let (Some(gh), Some(pr)) = (self.gh(), self.model.selected_summary().cloned()) else {
            return;
        };
        let body = self.message.read(cx).value().to_string();
        if !self.model.begin_action(action.progress()) {
            return;
        }
        let method = self.model.merge_method;
        let delete_branch = self.model.delete_branch;
        let store = PilotStore::for_project(&self.project);
        let task = cx.background_executor().spawn(async move {
            run_gh_action(&gh, action, &pr, &body, method, delete_branch, &store)
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |view, window, cx| {
                let ok = result.is_ok();
                if action == PrAction::Merge {
                    view.model.finish_merge(result);
                } else {
                    view.model.finish_action(result);
                }
                if ok {
                    if action != PrAction::Merge {
                        view.message
                            .update(cx, |input, cx| input.set_value("", window, cx));
                    }
                    view.refresh(cx);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Opens one changed file of the selected PR in the diff view.
    pub(super) fn open_file_diff(
        &self,
        path: &str,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(number) = self.model.selected else {
            return;
        };
        let Some(file_diff) = self.model.file_patch(path) else {
            return;
        };
        let rev = self
            .model
            .selected_summary()
            .map_or_else(String::new, |pr| format!("origin/{}", pr.head));
        let project = self.project.clone();
        let title = format!("PR #{number} · {path}");
        self.host.open_patch(
            PullRequestPatch {
                project,
                title,
                revision: rev,
                patch: file_diff,
            },
            window,
            cx,
        );
    }

    /// Checks the PR branch out in the project through the workspace's branch checkout.
    pub(super) fn checkout(&self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let Some(pr) = self.model.selected_summary() else {
            return;
        };
        let (number, head) = (pr.number, pr.head.clone());
        let project = self.project.clone();
        self.host.checkout(project, number, &head, window, cx);
    }
}

fn run_gh_action(
    gh: &GhCli,
    action: PrAction,
    pr: &PullRequestSummary,
    body: &str,
    method: MergeMethod,
    delete_branch: bool,
    store: &PilotStore,
) -> Result<String, String> {
    let number = pr.number;
    let result = match action {
        PrAction::Comment => gh
            .pr_comment(number, body)
            .map(|()| format!("Commented on #{number}.")),
        PrAction::Approve => gh
            .pr_review(number, ReviewAction::Approve, body)
            .map(|()| format!("Approved #{number}.")),
        PrAction::RequestChanges => gh
            .pr_review(number, ReviewAction::RequestChanges, body)
            .map(|()| format!("Requested changes on #{number}.")),
        PrAction::Merge => {
            let merged = gh
                .pr_merge(number, method, delete_branch, pr)
                .map(|()| format!("Merged #{number}."));
            if merged.is_ok()
                && let Err(err) = store.save_merge_method(method)
            {
                tracing::warn!(%err, "Could not remember the merge method");
            }
            merged
        }
    };
    result.map_err(|err| err.to_string())
}

impl std::fmt::Debug for PullRequestsView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PullRequestsView")
            .field("project", &self.project)
            .finish_non_exhaustive()
    }
}
