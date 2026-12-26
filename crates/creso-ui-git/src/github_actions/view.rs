//! The "Actions" view entity: loads workflow runs through `gh` and runs explicit operations.
//!
//! Every `gh` call runs on the background executor. Reads share one [`CancelToken`] that is
//! cancelled when the view is hidden or follows another project, so no read outlives its use.
//! The live refresh loop runs only while the view is on screen and ends at its first tick
//! after the view was hidden. Logs load only when the user opens a job.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use creso_github::actions::commands::{describe_action_error, describe_log_error};
use creso_github::actions::parse_dispatch_inputs;
use creso_github::{CancelToken, DispatchRequest, GhCli, GhStatus, RunJob, RunOperation};
use gpui_kit::component::input::InputState;
use gpui_kit::{AppContext as _, Context, Entity, Window};

use super::host::GitHubHost;
use super::model::{ActionsModel, Confirm, LIVE_STEP, LiveRefresh, LiveTick, RunList};
use creso_ui_shared::gh_status::SharedGhStatus;

pub struct ActionsView {
    pub(super) project: PathBuf,
    pub(super) host: Rc<dyn GitHubHost>,
    pub(super) model: ActionsModel,
    /// `gh` state as of the last check (`None` while checking).
    pub(super) gh: Option<GhStatus>,
    live: LiveRefresh,
    /// Cancels the reads in flight.
    reads: CancelToken,
    /// Ref field of the dispatch form.
    pub(super) ref_field: Option<Entity<InputState>>,
    /// One field per input of the selected workflow, in order.
    pub(super) input_fields: Vec<Entity<InputState>>,
}

impl ActionsView {
    pub fn new(project: PathBuf, host: Rc<dyn GitHubHost>, cx: &Context<'_, Self>) -> Self {
        Self {
            project,
            host,
            model: ActionsModel::default(),
            gh: SharedGhStatus::cached(cx).cloned(),
            live: LiveRefresh::default(),
            reads: CancelToken::new(),
            ref_field: None,
            input_fields: Vec::new(),
        }
    }

    /// The project whose repository the view shows.
    pub fn project(&self) -> &Path {
        &self.project
    }

    /// `true` for SSH projects, which `gh` cannot reach from this machine.
    pub(super) fn is_remote(&self) -> bool {
        creso_ssh::is_remote(&self.project)
    }

    /// Follows the window to another project: drops every result of the old repository.
    pub fn set_project(&mut self, project: &Path, cx: &mut Context<'_, Self>) {
        if self.project == project {
            return;
        }
        self.project = project.to_path_buf();
        self.cancel_reads();
        self.model.reset();
        self.ref_field = None;
        self.input_fields.clear();
        cx.notify();
    }

    /// The view was opened: check `gh`, load runs, and refresh live while it stays visible.
    pub fn opened(&mut self, cx: &mut Context<'_, Self>) {
        self.refresh(cx);
        self.start_live(cx);
    }

    fn cancel_reads(&mut self) {
        self.reads.cancel();
        self.reads = CancelToken::new();
        self.model.invalidate_loads();
    }

    /// `None` until `gh` is ready, and always for SSH projects (never run locally for them).
    fn gh(&self) -> Option<GhCli> {
        if self.is_remote() {
            return None;
        }
        let binary = self.gh.as_ref()?.ready_binary()?.to_path_buf();
        Some(GhCli::new(binary, Some(self.project.clone())))
    }

    /// A runner whose commands stop when the view is hidden.
    fn read_gh(&self) -> Option<GhCli> {
        Some(self.gh()?.with_cancel(self.reads.clone()))
    }

    /// Checks `gh`, then loads the runs (and the selected run and its log).
    pub(super) fn refresh(&self, cx: &Context<'_, Self>) {
        if self.is_remote() {
            return;
        }
        let status = SharedGhStatus::refresh(cx);
        cx.spawn(async move |this, cx| {
            let status = status.await;
            let _ = this.update(cx, |view, cx| {
                view.gh = Some(status);
                view.reload(cx);
                if let Some(log) = &view.model.log
                    && log.content.ready().is_none()
                    && !log.content.is_loading()
                {
                    let (job_id, name, failed) =
                        (log.job_id, log.job_name.clone(), log.failed_only);
                    view.load_log(job_id, name, failed, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Reloads the runs and the selected run without checking `gh` again.
    fn reload(&mut self, cx: &mut Context<'_, Self>) {
        self.load_list(cx);
        if let Some(id) = self.model.selected {
            self.load_detail(id, cx);
        }
    }

    fn load_list(&mut self, cx: &mut Context<'_, Self>) {
        let Some(gh) = self.read_gh() else {
            return;
        };
        let known_repo = self.model.repo();
        let (token, changed) = self.model.begin_list();
        self.live.reloaded();
        let task = cx.background_executor().spawn(async move {
            let repo = match known_repo {
                Some(repo) => repo,
                None => gh
                    .repo_info()
                    .map_err(|err| err.to_string())?
                    .name_with_owner
                    .into(),
            };
            let runs = gh.list_runs(&repo).map_err(|err| err.to_string())?;
            Ok(RunList {
                repo,
                runs: runs.into(),
            })
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |view, cx| {
                if view.model.apply_list(token, result) {
                    cx.notify();
                }
            });
        })
        .detach();
        if changed {
            cx.notify();
        }
    }

    /// Opens a run and loads its jobs.
    pub(super) fn open_run(&mut self, id: u64, cx: &mut Context<'_, Self>) {
        self.load_detail(id, cx);
        cx.notify();
    }

    fn load_detail(&mut self, id: u64, cx: &Context<'_, Self>) {
        let (Some(gh), Some(repo)) = (self.read_gh(), self.model.repo()) else {
            return;
        };
        let token = self.model.select(id);
        let task = cx
            .background_executor()
            .spawn(async move { gh.run_detail(&repo, id).map_err(|err| err.to_string()) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |view, cx| {
                if view.model.apply_detail(token, result) {
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn back_to_list(&mut self, cx: &mut Context<'_, Self>) {
        self.model.deselect();
        cx.notify();
    }

    /// Loads a job's log: only the failed steps when a step failed, the whole log otherwise.
    pub(super) fn open_job_log(&mut self, job: &RunJob, cx: &mut Context<'_, Self>) {
        let failed_only = job.failed_steps().next().is_some();
        self.load_log(job.id, job.name.clone(), failed_only, cx);
    }

    /// Switches the open log between the failed steps and the whole job.
    pub(super) fn toggle_log_scope(&mut self, cx: &mut Context<'_, Self>) {
        if let Some(log) = &self.model.log {
            let (job_id, name, failed) = (log.job_id, log.job_name.clone(), !log.failed_only);
            self.load_log(job_id, name, failed, cx);
        }
    }

    fn load_log(
        &mut self,
        job_id: u64,
        name: String,
        failed_only: bool,
        cx: &mut Context<'_, Self>,
    ) {
        let (Some(gh), Some(repo)) = (self.read_gh(), self.model.repo()) else {
            return;
        };
        let token = self.model.open_log(job_id, name, failed_only);
        let task = cx.background_executor().spawn(async move {
            gh.job_log(&repo, job_id, failed_only)
                .map_err(|err| describe_log_error(&err))
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |view, cx| {
                if view.model.apply_log(token, result) {
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn close_log(&mut self, cx: &mut Context<'_, Self>) {
        self.model.close_log();
        cx.notify();
    }

    /// Asks to confirm an operation on the selected run.
    pub(super) fn request(&mut self, operation: RunOperation, cx: &mut Context<'_, Self>) {
        if self.model.request(operation) {
            cx.notify();
        }
    }

    pub(super) fn cancel_confirm(&mut self, cx: &mut Context<'_, Self>) {
        self.model.cancel_confirm();
        cx.notify();
    }

    /// Submits the confirmed request (never cancelled by hiding the view).
    pub(super) fn confirm(&mut self, cx: &mut Context<'_, Self>) {
        let Some(gh) = self.gh() else {
            return;
        };
        let Some((confirm, token)) = self.model.confirm() else {
            cx.notify();
            return;
        };
        match confirm {
            Confirm::Operation {
                operation,
                repo,
                run,
            } => {
                let target = run.clone();
                let task = cx.background_executor().spawn(async move {
                    gh.run_operation(&repo, operation, run.id)
                        .map(|()| operation.done(&run))
                        .map_err(|err| {
                            describe_action_error(
                                creso_i18n::library_text(operation.verb()),
                                &repo,
                                &err,
                            )
                        })
                });
                cx.spawn(async move |this, cx| {
                    let result = task.await;
                    let _ = this.update(cx, |view, cx| {
                        let ok = result.is_ok();
                        if !view
                            .model
                            .finish_operation(token, operation, &target, result)
                        {
                            return;
                        }
                        if ok {
                            view.reload(cx);
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
            Confirm::Dispatch {
                repo,
                workflow,
                request,
            } => {
                let task = cx.background_executor().spawn(async move {
                    gh.dispatch_workflow(&repo, &request)
                        .map(|()| {
                            tr!(
                                "git.github_actions.started_on_the_run_shows_up",
                                workflow = workflow.name,
                                git_ref = request.git_ref
                            )
                        })
                        .map_err(|err| {
                            describe_action_error(
                                tr!("git.github_actions.run_this_workflow"),
                                &repo,
                                &err,
                            )
                        })
                });
                cx.spawn(async move |this, cx| {
                    let result = task.await;
                    let _ = this.update(cx, |view, cx| {
                        let ok = result.is_ok();
                        if !view.model.finish_dispatch(token, result) {
                            return;
                        }
                        if ok {
                            view.ref_field = None;
                            view.input_fields.clear();
                            view.reload(cx);
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
        }
        cx.notify();
    }

    /// Opens the "Run workflow" form and loads the workflows.
    pub(super) fn open_dispatch(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let (Some(gh), Some(repo)) = (self.read_gh(), self.model.repo()) else {
            return;
        };
        let token = self.model.open_dispatch();
        let default_ref = self
            .model
            .selected_run()
            .map_or_else(String::new, |run| run.branch.clone());
        self.ref_field = Some(cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(tr!("git.github_actions.branch_or_tag_e_g_main"))
                .default_value(default_ref)
        }));
        self.input_fields.clear();
        let task = cx.background_executor().spawn(async move {
            let workflows = gh.list_workflows(&repo).map_err(|err| err.to_string())?;
            let default_branch = gh.repo_info().ok().map(|info| info.default_branch);
            Ok((workflows, default_branch))
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |view, window, cx| {
                let (result, default_branch) = match result {
                    Ok((workflows, branch)) => (Ok(workflows), branch),
                    Err(err) => (Err(err), None),
                };
                if view.model.apply_workflows(token, result) {
                    view.fill_default_ref(default_branch, window, cx);
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn fill_default_ref(
        &self,
        branch: Option<String>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let (Some(field), Some(branch)) = (&self.ref_field, branch) else {
            return;
        };
        if field.read(cx).value().trim().is_empty() {
            field.update(cx, |field, cx| field.set_value(branch, window, cx));
        }
    }

    pub(super) fn close_dispatch(&mut self, cx: &mut Context<'_, Self>) {
        self.model.close_dispatch();
        self.ref_field = None;
        self.input_fields.clear();
        cx.notify();
    }

    /// Picks the workflow to dispatch and reads its inputs at the entered ref.
    pub(super) fn select_workflow(&mut self, id: u64, window: &Window, cx: &mut Context<'_, Self>) {
        let (Some(gh), Some(repo)) = (self.read_gh(), self.model.repo()) else {
            return;
        };
        let git_ref = self.entered_ref(cx);
        let Some(token) = self.model.select_workflow(id, &git_ref) else {
            return;
        };
        self.input_fields.clear();
        let task = cx.background_executor().spawn(async move {
            gh.workflow_yaml(&repo, id, &git_ref)
                .map(|yaml| parse_dispatch_inputs(&yaml))
                .map_err(|err| err.to_string())
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |view, window, cx| {
                let defaults: Vec<String> = match &result {
                    Ok(Some(inputs)) => inputs.iter().map(|input| input.default.clone()).collect(),
                    Ok(None) | Err(_) => Vec::new(),
                };
                if view.model.apply_inputs(token, result) {
                    view.input_fields = defaults
                        .into_iter()
                        .map(|default| {
                            cx.new(|cx| InputState::new(window, cx).default_value(default))
                        })
                        .collect();
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn entered_ref(&self, cx: &Context<'_, Self>) -> String {
        self.ref_field.as_ref().map_or_else(String::new, |field| {
            field.read(cx).value().trim().to_owned()
        })
    }

    /// Sets an input value from a choice or boolean pill.
    pub(super) fn set_input_value(
        &self,
        index: usize,
        value: String,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if let Some(field) = self.input_fields.get(index) {
            field.update(cx, |field, cx| field.set_value(value, window, cx));
            cx.notify();
        }
    }

    /// Validates the form and asks to confirm the dispatch. When the ref changed since the
    /// inputs were read, they are read again at the new ref first.
    pub(super) fn request_dispatch(&mut self, window: &Window, cx: &mut Context<'_, Self>) {
        let Some(dispatch) = &self.model.dispatch else {
            return;
        };
        let Some(workflow) = dispatch.selected_workflow().cloned() else {
            return;
        };
        let git_ref = self.entered_ref(cx);
        if git_ref != dispatch.inputs_ref {
            self.select_workflow(workflow.id, window, cx);
            if let Some(dispatch) = &mut self.model.dispatch {
                dispatch.error = Some(tr!(
                    "git.github_actions.the_inputs_were_read_again_for",
                    git_ref
                ));
            }
            return;
        }
        let Some(Some(inputs)) = dispatch.inputs.ready().cloned() else {
            return;
        };
        let values: Vec<String> = self
            .input_fields
            .iter()
            .map(|field| field.read(cx).value().to_string())
            .collect();
        match DispatchRequest::build(workflow.id, &git_ref, &inputs, &values) {
            Ok(request) => {
                self.model.request_dispatch(workflow, request);
            }
            Err(err) => {
                if let Some(dispatch) = &mut self.model.dispatch {
                    dispatch.error = Some(err);
                }
            }
        }
        cx.notify();
    }

    /// Starts the live refresh loop unless one runs.
    fn start_live(&mut self, cx: &Context<'_, Self>) {
        if self.is_remote() {
            return;
        }
        let Some(id) = self.live.start() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(LIVE_STEP).await;
                let keep = this.update(cx, |view, cx| {
                    let visible = view.is_visible(cx);
                    let interval = view.model.live_interval();
                    match view
                        .live
                        .tick(id, visible, view.model.list_in_flight(), interval)
                    {
                        LiveTick::Stop => {
                            if !visible {
                                view.cancel_reads();
                            }
                            false
                        }
                        LiveTick::Skip => true,
                        LiveTick::Refresh => {
                            view.reload(cx);
                            true
                        }
                    }
                });
                if !keep.unwrap_or(false) {
                    break;
                }
            }
        })
        .detach();
    }

    /// `true` while the fullscreen AI workspace shows this view (read outside `render`).
    fn is_visible(&self, cx: &gpui_kit::App) -> bool {
        self.host.shows_actions(cx)
    }
}

impl std::fmt::Debug for ActionsView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ActionsView")
            .field("project", &self.project)
            .finish_non_exhaustive()
    }
}
