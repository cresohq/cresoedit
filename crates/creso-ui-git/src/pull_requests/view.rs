//! The "Pull requests" view entity: loads PRs through `gh` and runs PR actions.
//!
//! Every `gh` call runs on the background executor and only while the view is open or the user
//! acts. Nothing polls: the list refreshes when the view opens and on the Refresh button.

use creso_ui_shared::localized_input::LocalizedPlaceholder as _;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use creso_agents::ProviderId;
use creso_github::{
    CancelToken, GhCli, GhError, GhStatus, MergeMethod, PullRequestDetail, PullRequestState,
    PullRequestSummary, ReviewAction,
};
use creso_kit::component::input::{InputEvent, TextareaState};
use creso_kit::{App, AppContext as _, Context, Entity, Subscription, Window};
use creso_pilot::PilotStore;

use super::host::{PullRequestHost, PullRequestPatch};
use super::model::{ActionKind, PrKey, PrViewModel};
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
    fn progress(self) -> &'static str {
        match self {
            Self::Comment => tr!("git.pull_requests.posting_comment"),
            Self::Approve => tr!("git.pull_requests.approving"),
            Self::RequestChanges => tr!("git.pull_requests.requesting_changes"),
            Self::Merge => tr!("git.pull_requests.merging"),
        }
    }
}

pub struct PullRequestsView {
    pub(super) project: PathBuf,
    pub(super) host: Rc<dyn PullRequestHost>,
    pub(super) model: PrViewModel,
    /// `gh` state as of the last refresh (`None` while checking).
    pub(super) gh: Option<GhStatus>,
    /// Cancels in-flight read commands when switching projects.
    reads: CancelToken,
    /// Comment / review message for the currently selected PR.
    pub(super) message: Entity<TextareaState>,
    _message_subscription: Subscription,
    /// Review chat per `(project, PR)`, reused when "Review with agent" is clicked again.
    pub(super) review_chats: HashMap<PrKey, (ProviderId, String)>,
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
                .localized_placeholder(
                    || tr!("git.pull_requests.comment_or_review_message_markdown"),
                    window,
                    cx,
                )
        });
        let message_subscription = cx.subscribe(&message, |this, input, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                let text = input.read(cx).value();
                this.model.set_selected_draft(text.as_ref());
            }
        });
        let model = PrViewModel::new(project.clone());
        Self {
            project,
            host,
            model,
            gh: SharedGhStatus::cached(cx).cloned(),
            reads: CancelToken::new(),
            message,
            _message_subscription: message_subscription,
            review_chats: HashMap::new(),
        }
    }

    /// The project whose repository the view currently targets.
    pub fn project(&self) -> &Path {
        &self.project
    }

    /// `true` when the view has not loaded the active project's pull requests yet (e.g. after
    /// switching projects while hidden).
    pub const fn needs_refresh(&self) -> bool {
        self.model.needs_refresh()
    }

    /// Follows the window to another project: saves the active PR's draft, cancels in-flight
    /// reads, and invalidates the previous repository's state.
    pub fn set_project(&mut self, project: &Path, cx: &mut Context<'_, Self>) {
        if self.project == project {
            return;
        }
        self.save_selected_draft(cx);
        self.project = project.to_path_buf();
        self.reads.cancel();
        self.reads = CancelToken::new();
        self.model.set_project(project);
        cx.notify();
    }

    /// Snapshots the live textarea into the currently selected PR's isolated draft slot.
    pub(super) fn save_selected_draft(&mut self, cx: &App) {
        if self.model.selected.is_some() {
            let text = self.message.read(cx).value();
            self.model.set_selected_draft(text.as_ref());
        }
    }

    /// Working directories currently used by active agent chats or fix worktree setups.
    pub(super) fn active_worktrees(&self, cx: &App) -> HashSet<PathBuf> {
        let mut active = self.host.active_worktrees(&self.project, cx);
        let dir = PilotStore::for_project(&self.project).pr_worktrees_dir();
        for number in self.model.in_flight_fix_prs(&self.project) {
            active.insert(dir.join(format!("pr-{number}")));
        }
        active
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

    fn read_gh(&self) -> Option<GhCli> {
        Some(self.gh()?.with_cancel(self.reads.clone()))
    }

    /// Checks `gh`, then loads the PR list (and the open PR's detail).
    pub fn refresh(&mut self, cx: &mut Context<'_, Self>) {
        let status = SharedGhStatus::refresh(cx);
        let generation = self.model.begin_refresh();
        let store = PilotStore::for_project(&self.project);
        let merge_method = cx
            .background_executor()
            .spawn(async move { store.merge_method() });
        cx.spawn(async move |this, cx| {
            let status = status.await;
            let merge_method = merge_method.await;
            let _ = this.update(cx, |view, cx| {
                if !view.model.apply_refresh(generation, merge_method) {
                    return;
                }
                view.gh = Some(status);
                view.load_list(cx);
                if let Some(number) = view.model.selected {
                    view.load_detail(number, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn load_list(&mut self, cx: &mut Context<'_, Self>) {
        let Some(read_gh) = self.read_gh() else {
            return;
        };
        let prune_gh = self.gh();
        let generation = self.model.begin_list();
        let project = self.project.clone();
        let task = cx
            .background_executor()
            .spawn(async move { read_gh.list_open_prs().map_err(|err| err.to_string()) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |view, cx| {
                let open_for_prune = result.as_ref().ok().and_then(|prs| {
                    (!creso_github::pr::open_pr_list_is_truncated(prs))
                        .then(|| prs.iter().map(|pr| pr.number).collect::<Vec<u64>>())
                });
                if view.model.apply_list(generation, result) {
                    if let (Some(open), Some(gh)) = (open_for_prune, prune_gh)
                        && view.project == project
                    {
                        let in_use = view.active_worktrees(cx);
                        let prune_project = project.clone();
                        cx.background_executor()
                            .spawn(async move {
                                super::fix::prune_fix_worktrees(
                                    &prune_project,
                                    &open,
                                    &in_use,
                                    |number| {
                                        matches!(
                                            gh.pr_state(number),
                                            Ok(PullRequestState::Closed | PullRequestState::Merged)
                                        )
                                    },
                                );
                            })
                            .detach();
                    }
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// Opens a PR's detail, restores its isolated draft, and loads its diff.
    pub(super) fn open_pr(&mut self, number: u64, window: &mut Window, cx: &mut Context<'_, Self>) {
        if self.gh.as_ref().and_then(GhStatus::ready_binary).is_none() {
            return;
        }
        if self.model.selected != Some(number) {
            self.save_selected_draft(cx);
        }
        let generation = self.model.select(number);
        let draft = self.model.selected_draft().to_owned();
        if self.message.read(cx).value().as_ref() != draft.as_str() {
            self.message
                .update(cx, |input, cx| input.set_value(draft, window, cx));
        }
        self.spawn_detail_load(number, generation, cx);
        cx.notify();
    }

    fn load_detail(&mut self, number: u64, cx: &Context<'_, Self>) {
        let generation = self.model.select(number);
        self.spawn_detail_load(number, generation, cx);
    }

    fn spawn_detail_load(&self, number: u64, generation: u64, cx: &Context<'_, Self>) {
        let Some(gh) = self.read_gh() else {
            return;
        };
        let task = cx.background_executor().spawn(async move {
            let detail: Result<PullRequestDetail, GhError> = gh.pr_detail(number);
            detail.map_err(|err| err.to_string()).map(|detail| {
                let diff = gh.pr_diff(number).map_err(|err| err.to_string());
                (detail, diff)
            })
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
    }

    pub(super) fn back_to_list(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.save_selected_draft(cx);
        self.model.deselect();
        if !self.message.read(cx).value().is_empty() {
            self.message
                .update(cx, |input, cx| input.set_value("", window, cx));
        }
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
        self.save_selected_draft(cx);
        let body = self.model.selected_draft().to_owned();
        let (kind, submitted_draft) = if action == PrAction::Merge {
            (ActionKind::Merge, None)
        } else {
            (ActionKind::DraftSubmit, Some(body.clone()))
        };
        let Some(token) = self
            .model
            .begin_action(action.progress(), kind, submitted_draft)
        else {
            return;
        };
        let method = self.model.merge_method;
        let delete_branch = self.model.delete_branch;
        let store = PilotStore::for_project(&token.target.project);
        let task = cx.background_executor().spawn(async move {
            run_gh_action(&gh, action, &pr, &body, method, delete_branch, &store)
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |view, window, cx| {
                let ok = result.is_ok();
                view.save_selected_draft(cx);
                let completion = view.model.finish_action(&token, result);
                if !completion.applied {
                    return;
                }
                if completion.clear_editor && !view.message.read(cx).value().is_empty() {
                    view.message
                        .update(cx, |input, cx| input.set_value("", window, cx));
                }
                if ok && view.project == token.target.project {
                    view.refresh(cx);
                }
                if completion.view_changed {
                    cx.notify();
                }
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
        let title = tr!("git.pull_requests.pr", number, path);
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
            .map(|()| tr!("git.pull_requests.commented_on", number)),
        PrAction::Approve => gh
            .pr_review(number, ReviewAction::Approve, body)
            .map(|()| tr!("git.pull_requests.approved", number)),
        PrAction::RequestChanges => gh
            .pr_review(number, ReviewAction::RequestChanges, body)
            .map(|()| tr!("git.pull_requests.requested_changes_on", number)),
        PrAction::Merge => {
            let merged = gh
                .pr_merge(number, method, delete_branch, pr)
                .map(|()| tr!("git.pull_requests.merged", number));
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
