//! Starting and following one run of a routine.
//!
//! A run starts a new full-auto chat in the project folder or in the routine's own worktree. It
//! tries the routine's provider first, then Creso Pilot's provider list of the project; each
//! provider that fails or hits its usage limit hands the run to the next one in a new chat. When
//! no provider is left, the run is skipped (all were at their usage limit) or failed.

use creso_ui_agents::chats;
use std::collections::BTreeMap;
use std::path::PathBuf;

use creso_agents::ProviderId;
use creso_core::clock::unix_secs_signed;
use creso_github::GhCli;
use creso_kit::{App, Context};
use creso_pilot::routine::run::{
    branch_name, chat_title, exhausted_outcome, provider_order, takeover_prompt,
};
use creso_pilot::routine::{Routine, RoutineFolder, RunRecord, RunResult};
use creso_pilot::{
    FailureKind, PilotProvider, PilotSettings, classify_failure, config_with_thinking,
    resolve_thinking,
};
use jiff::ZonedDateTime;

use super::project::RoutineProject;
use super::worktree::{self, PrepareWorktree};
use crate::automation::{self, Env, TurnEnd, UnattendedChat};
use crate::pilot::PilotHub;
use creso_chats_client::words::ChatError;
use creso_ui_shared::agent_profiles::SharedAgentProfiles;
use creso_ui_shared::gh_status::SharedGhStatus;

/// A run in progress.
pub(crate) struct ActiveRun {
    providers: Vec<PilotProvider>,
    /// Provider entry tried now.
    index: usize,
    /// Why each provider tried so far stopped.
    failures: Vec<(ProviderId, FailureKind)>,
    run_cwd: PathBuf,
    prompt: String,
    title: String,
    /// Chat of the provider working now.
    chat_id: Option<String>,
}

/// A chat that starts for a run.
struct Start {
    id: String,
    /// The run's provider entry.
    index: usize,
    provider: ProviderId,
}

/// Everything a run needs from the background: the Pilot settings (provider fallback list,
/// base branch) and the folder the agent works in.
struct Prepared {
    settings: PilotSettings,
    run_cwd: Result<PathBuf, String>,
}

impl RoutineProject {
    /// Whether the agent of an interrupted run still works: it went on while the editor was
    /// closed. A new run would work next to it, in the same folder.
    pub(super) fn agent_went_on(&self, id: &str, cx: &App) -> bool {
        self.routine(id)
            .and_then(Routine::interrupted_chat)
            .zip(automation::host(cx))
            .is_some_and(|(chat_id, host)| host.is_working_chat(&self.project, chat_id, cx))
    }

    /// Starts a run of routine `id` now (`scheduled` = by the schedule, else "Run now").
    pub(crate) fn start_run(&mut self, id: &str, scheduled: bool, cx: &mut Context<'_, Self>) {
        let now = unix_secs_signed();
        let works_on = self.agent_went_on(id, cx);
        let Some(routine) = self.routine_mut(id) else {
            return;
        };
        if routine.is_running() {
            return;
        }
        if works_on {
            let detail = String::from(tr!("routines.runner.last_agent_still_works"));
            routine.push_run(RunRecord::skipped(now, scheduled, detail));
            self.save(cx);
            self.changed(cx);
            return;
        }
        routine.push_run(RunRecord::started(now, scheduled));
        let name = routine.name.clone();
        let folder = routine.folder;
        let worktree_path = self.store.routine_worktree(id);
        self.save(cx);
        self.changed(cx);
        tracing::info!(id, scheduled, ?folder, "Routine run starts");

        // Newest in-memory Pilot settings when the Pilot view was opened, else read from disk.
        let loaded = PilotHub::get(&self.project, cx).and_then(|p| p.read(cx).settings.clone());
        let store = self.store.clone();
        let project = self.project.clone();
        let gh = gh_for(&project, cx);
        let stamp = ZonedDateTime::now().strftime("%Y%m%d-%H%M%S").to_string();
        let task = cx.background_executor().spawn(async move {
            let settings = loaded
                .or_else(|| {
                    store
                        .load_settings()
                        .inspect_err(|err| {
                            tracing::warn!(%err, "A routine runs without the Pilot settings");
                        })
                        .ok()
                        .flatten()
                })
                .unwrap_or_default();
            let run_cwd = match folder {
                RoutineFolder::Project => Ok(project.clone()),
                RoutineFolder::Worktree => worktree::prepare(&PrepareWorktree {
                    project,
                    worktree: worktree_path.clone(),
                    branch: branch_name(&name, &stamp),
                    base: settings.base_branch.clone(),
                    gh,
                })
                .map(|()| worktree_path),
            };
            Prepared { settings, run_cwd }
        });
        let id = id.to_owned();
        cx.spawn(async move |this, cx| {
            let prepared = task.await;
            let _ = this.update(cx, |project, cx| project.begin(&id, prepared, cx));
        })
        .detach();
    }

    fn begin(&mut self, id: &str, prepared: Prepared, cx: &mut Context<'_, Self>) {
        let Some(routine) = self.routine(id).filter(|r| r.is_running()) else {
            return;
        };
        let run_cwd = match prepared.run_cwd {
            Ok(cwd) => cwd,
            Err(err) => {
                tracing::warn!(%err, id, "Routine worktree could not be prepared");
                self.finish_run(id, RunResult::Failed, err, cx);
                return;
            }
        };
        let today = creso_pilot::routine::next_run::local_date(
            unix_secs_signed(),
            &jiff::tz::TimeZone::system(),
        );
        let title = today.map_or_else(
            || tr!("routines.runner.routine", routine = routine.name),
            |date| chat_title(&routine.name, date),
        );
        let run = ActiveRun {
            providers: provider_order(&routine.provider, &prepared.settings.providers),
            index: 0,
            failures: Vec::new(),
            run_cwd,
            prompt: routine.prompt.clone(),
            title,
            chat_id: None,
        };
        self.runs.insert(id.to_owned(), run);
        self.try_next_provider(id, cx);
    }

    /// Starts the current provider entry, or the next usable one.
    fn try_next_provider(&mut self, id: &str, cx: &mut Context<'_, Self>) {
        loop {
            let Some(run) = self.runs.get_mut(id) else {
                return;
            };
            let Some(entry) = run.providers.get(run.index).cloned() else {
                let (result, detail) = exhausted_outcome(&run.failures);
                self.finish_run(id, result, detail, cx);
                return;
            };
            if let Some(kind) = unusable(entry.provider, cx) {
                run.failures.push((entry.provider, kind));
                run.index += 1;
                continue;
            }
            let prompt = match run.failures.last() {
                Some((previous, kind)) if run.chat_id.is_some() => {
                    takeover_prompt(&run.prompt, *previous, *kind)
                }
                _ => run.prompt.clone(),
            };
            let chat = UnattendedChat {
                project: self.project.clone(),
                run_cwd: run.run_cwd.clone(),
                provider: entry.provider,
                profile_id: entry.profile_id.clone(),
                model: entry.model.clone(),
                initial_config: run_config(&self.project, &entry, cx),
                prompt,
                title: run.title.clone(),
                full_auto: true,
                env: Env::default(),
            };
            let Some(host) = automation::host(cx) else {
                run.failures
                    .push((entry.provider, FailureKind::Unavailable));
                run.index += 1;
                continue;
            };
            let start = Start {
                id: id.to_owned(),
                index: run.index,
                provider: entry.provider,
            };
            let this = cx.weak_entity();
            let project = self.project.clone();
            host.start_chat(
                chat,
                Box::new(move |started, cx| {
                    let chat_id = started.as_ref().ok().cloned();
                    let taken =
                        this.update(cx, |routines, cx| routines.on_start(&start, started, cx));
                    // The run ended meanwhile: nobody waits for this chat.
                    if let Some(chat_id) = chat_id.filter(|_| !taken.unwrap_or_default()) {
                        host.stop_chat(&project, &chat_id, cx);
                    }
                }),
                cx,
            );
            return;
        }
    }

    /// The chat of a run started, or could not. Returns `false` when the run does not wait for
    /// it any more.
    fn on_start(
        &mut self,
        start: &Start,
        started: Result<String, ChatError>,
        cx: &mut Context<'_, Self>,
    ) -> bool {
        let Some(run) = self
            .runs
            .get_mut(&start.id)
            .filter(|run| run.index == start.index)
        else {
            return false;
        };
        match started {
            Ok(chat_id) => self.agent_started(&start.id, chat_id, start.provider, cx),
            Err(err) => {
                tracing::warn!(%err, provider = %start.provider, "Routine provider could not start");
                run.failures
                    .push((start.provider, automation::start_failure(&err)));
                run.index += 1;
                self.try_next_provider(&start.id, cx);
            }
        }
        true
    }

    fn agent_started(
        &mut self,
        id: &str,
        chat_id: String,
        provider: ProviderId,
        cx: &mut Context<'_, Self>,
    ) {
        if let Some(run) = self.runs.get_mut(id) {
            run.chat_id = Some(chat_id.clone());
        }
        if let Some(record) = self.routine_mut(id).and_then(|r| r.running_mut()) {
            record.chat_ids.push(chat_id.clone());
            record.provider = Some(provider);
        }
        let this = cx.weak_entity();
        let routine_id = id.to_owned();
        let watched = chat_id.clone();
        // The run handles usage limits itself (provider fallback), like Creso Pilot.
        if let Some(host) = automation::host(cx) {
            host.watch_turn(
                &self.project,
                chat_id,
                Box::new(move |end, cx| {
                    let _ = this.update(cx, |project, cx| {
                        project.on_turn_end(&routine_id, &watched, &end, cx);
                    });
                }),
                cx,
            );
        }
        self.save(cx);
        self.changed(cx);
    }

    fn on_turn_end(&mut self, id: &str, chat_id: &str, end: &TurnEnd, cx: &mut Context<'_, Self>) {
        // A chat of an earlier run (stopped, or replaced by the next provider) ends nothing.
        if self.runs.get(id).and_then(|run| run.chat_id.as_deref()) != Some(chat_id) {
            return;
        }
        if end.cancelled {
            self.finish_run(
                id,
                RunResult::Stopped,
                String::from(tr!("routines.runner.stopped_by_you")),
                cx,
            );
            return;
        }
        if end.ok {
            self.finish_run(id, RunResult::Done, String::new(), cx);
            return;
        }
        let Some(run) = self.runs.get_mut(id) else {
            return;
        };
        let error = end.error.as_ref().map(ToString::to_string);
        let kind = classify_failure(error.as_deref().unwrap_or_default());
        if let Some(entry) = run.providers.get(run.index) {
            run.failures.push((entry.provider, kind));
        }
        run.index += 1;
        tracing::info!(id, ?kind, "Routine provider stopped; trying the next one");
        self.try_next_provider(id, cx);
    }

    fn finish_run(
        &mut self,
        id: &str,
        result: RunResult,
        detail: String,
        cx: &mut Context<'_, Self>,
    ) {
        self.runs.remove(id);
        let Some(record) = self.routine_mut(id).and_then(|r| r.running_mut()) else {
            return;
        };
        record.result = result;
        record.detail = detail;
        record.finished_at = Some(unix_secs_signed());
        tracing::info!(id, ?result, "Routine run ended");
        self.save(cx);
        self.changed(cx);
    }

    /// Stops the run of routine `id` right away and cancels its chat's turn if the agent works.
    /// The chat stays as an ordinary chat.
    pub(crate) fn stop_run(&mut self, id: &str, cx: &mut Context<'_, Self>) {
        // `None` while the run is still preparing (worktree): nothing to cancel yet.
        if let Some(chat_id) = self.runs.get(id).and_then(|run| run.chat_id.as_deref())
            && let Some(host) = automation::host(cx)
        {
            host.stop_chat(&self.project, chat_id, cx);
        }
        self.finish_run(
            id,
            RunResult::Stopped,
            String::from(tr!("routines.runner.stopped_by_you")),
            cx,
        );
    }

    /// Cancels the agent's turn in the chat of every run in progress (Routines turned off).
    pub(super) fn cancel_run_chats(&self, cx: &mut Context<'_, Self>) {
        let Some(host) = automation::host(cx) else {
            return;
        };
        for chat_id in self.runs.values().filter_map(|run| run.chat_id.as_deref()) {
            host.stop_chat(&self.project, chat_id, cx);
        }
    }
}

/// Why `provider` cannot run now (disabled or not installed), if it cannot.
fn unusable(provider: ProviderId, cx: &App) -> Option<FailureKind> {
    let enabled = cx
        .try_global::<SharedAgentProfiles>()
        .is_some_and(|p| p.config.is_provider_enabled(provider));
    let installed = automation::host(cx).is_some_and(|host| host.is_installed(provider, cx));
    (!enabled || !installed).then_some(FailureKind::Unavailable)
}

/// Start config with the entry's thinking level; `None` keeps the workspace's preferred config.
fn run_config(
    project: &std::path::Path,
    entry: &PilotProvider,
    cx: &App,
) -> Option<BTreeMap<String, String>> {
    let known = chats::thought_options(entry.provider, entry.model.as_deref(), cx);
    let thinking = resolve_thinking(None, entry.thinking.as_ref(), &known)?;
    let preferred = automation::host(cx).map_or_else(BTreeMap::new, |host| {
        host.preferred_config(project, entry.provider, cx)
    });
    Some(config_with_thinking(preferred, Some(&thinking), &known))
}

/// `gh` for the project when it is installed and signed in (finds the default branch).
fn gh_for(project: &std::path::Path, cx: &App) -> Option<GhCli> {
    let binary = SharedGhStatus::cached(cx)?.ready_binary()?.to_path_buf();
    Some(GhCli::new(binary, Some(project.to_path_buf())))
}
