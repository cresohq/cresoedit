//! One project's Creso Pilot: settings, state machine, queue, current run, results.
//!
//! The entity does nothing until the user opens the Pilot view or its settings, or presses Play:
//! settings are loaded on first open, the queue only on open/refresh/Play, and while running up to the
//! "parallel issues" setting are in flight ([`FleetState`]). The only timer is the retry timer
//! while a run waits for a provider (one timer for the earliest retry).

use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;

use creso_agents::ProviderId;
use creso_core::clock::unix_secs;
use creso_github::{GhCli, IssueSummary, RepoInfo};
use creso_kit::{Context, EventEmitter, Task};
use creso_pilot::{
    ArchiveOp, FailureKind, FleetEvent, FleetMode, FleetState, IssueResult, MAX_PARALLEL,
    ManualTestList, ManualTestOp, PilotProvider, PilotSettings, PilotStore, ProviderAvailability,
    ProviderBlock, QueueEntry, SharedLimits, StopReason, StoreError, UserTemplates,
};

use super::PilotHub;
use super::archive::ArchiveState;
use super::left_behind::LeftBehind;
use super::manual_test_text::{ManualTestText, manual_test_texts};
use super::retry::RetryRequest;
use super::retry_timer::RetrySchedule;
use super::save_queue::CoalescedSave;
use super::settings_draft::UnsavedSettings;
use super::template_load::load_synced_settings;
use creso_ui_shared::gh_status::SharedGhStatus;

/// An issue being worked on.
#[derive(Debug, Clone)]
pub(crate) struct CurrentRun {
    pub(crate) issue: IssueSummary,
    /// Slot of the run (1 to 4): names its build folder (`{slot}`, `CRESO_PILOT_SLOT`).
    pub(crate) slot: u8,
    pub(crate) base: String,
    pub(crate) branch: String,
    pub(crate) worktree: PathBuf,
    /// Unix seconds when work on the issue started.
    pub(crate) started_at: u64,
    pub(crate) providers: Vec<creso_pilot::PilotProvider>,
    /// Per provider: availability for this round (cleared on retry, limits kept).
    pub(crate) availability: Vec<ProviderAvailability>,
    /// Per provider: why it could not run this round (parallel to `availability`).
    pub(crate) blocks: Vec<Option<ProviderBlock>>,
    /// Why no provider could run the issue (shown while waiting for a provider).
    pub(crate) waiting_reason: Option<StopReason>,
    /// Chat of the current agent run.
    pub(crate) chat_id: Option<String>,
    /// Provider of the current agent run.
    pub(crate) provider: Option<ProviderId>,
    /// Provider entry of the current agent run (counts as active for the other runs' picks
    /// while the run's agent works).
    pub(crate) entry: Option<PilotProvider>,
    /// Unix seconds when the current agent turn started (a success after a limit was seen
    /// clears the limit for every run).
    pub(crate) turn_started_at: u64,
    /// Per provider: already tried in this round (parallel to `providers`).
    pub(crate) tried: Vec<bool>,
    /// Why the previous provider stopped (for the takeover prompt; cleared on retry).
    pub(crate) last_failure: Option<(ProviderId, FailureKind)>,
    /// Per provider: its chat that a usage limit interrupted in this run, continued when the
    /// provider runs again (parallel to `providers`).
    pub(crate) limited_chats: Vec<Option<String>>,
    /// Why the newest earlier chat of this run ended before it was finished (kept on retry).
    pub(crate) interrupted: Option<(ProviderId, FailureKind)>,
    /// Final message of the finished agent run.
    pub(crate) final_text: String,
    /// Why preparing the issue failed.
    pub(crate) prepare_error: Option<String>,
    /// Why the run fails after it was prepared (merge conflicts the agent could not resolve).
    pub(crate) fail_reason: Option<String>,
    /// The issue is a retry of a failed run: its chat is continued (first provider only).
    pub(crate) retry: Option<RetryRequest>,
}

impl CurrentRun {
    /// A run that starts now, with nothing prepared or tried yet.
    pub(super) fn new(issue: IssueSummary, slot: u8, providers: Vec<PilotProvider>) -> Self {
        Self {
            issue,
            slot,
            base: String::new(),
            branch: String::new(),
            worktree: PathBuf::new(),
            started_at: unix_secs(),
            availability: vec![ProviderAvailability::Available; providers.len()],
            blocks: vec![None; providers.len()],
            limited_chats: vec![None; providers.len()],
            tried: vec![false; providers.len()],
            waiting_reason: None,
            providers,
            chat_id: None,
            provider: None,
            entry: None,
            turn_started_at: 0,
            last_failure: None,
            interrupted: None,
            final_text: String::new(),
            prepare_error: None,
            fail_reason: None,
            retry: None,
        }
    }
}

/// Notifies remote observers that something visible changed.
pub(crate) struct PilotChanged;

pub struct PilotProject {
    pub(crate) project: PathBuf,
    pub(crate) store: PilotStore,
    /// `None` until loaded from disk.
    pub(crate) settings: Option<PilotSettings>,
    /// Why `settings.json` could not be read: `settings` are defaults the user did not choose.
    pub(crate) settings_error: Option<String>,
    /// Why the results, the manual tests, or `workflow.md` are missing.
    pub(crate) load_problem: Option<String>,
    /// Edits left unsaved when Settings closed; the next Settings → Creso Pilot continues them.
    pub(super) unsaved_settings: Option<UnsavedSettings>,
    /// Coalesces rapid settings edits so at most one save runs at a time and the newest lands last.
    settings_saves: CoalescedSave<PilotSettings>,
    /// Active background save for `settings.json`.
    settings_save: Option<Task<()>>,
    /// Mode and runs of the coordinator.
    pub(crate) fleet: FleetState,
    pub(crate) queue: Vec<QueueEntry>,
    pub(crate) queue_loading: bool,
    /// Unix seconds of the last successful queue load (the Companion reloads older queues).
    pub(crate) queue_loaded_at: Option<u64>,
    /// Issues in flight, by issue number (the coordinator's runs).
    pub(crate) runs: BTreeMap<u64, CurrentRun>,
    /// Issues left behind by a CresoEdit that ended, and the record that finds this one's.
    pub(crate) left_behind: LeftBehind,
    /// Usage limits any run hit, so no other run starts that account until it resets.
    pub(crate) limits: SharedLimits,
    /// The accounts the chat logic was told this project waits for.
    pub(super) published_waits: Vec<(ProviderId, Option<String>)>,
    pub(crate) results: Vec<IssueResult>,
    /// Archived results, read when the Pilot view opens.
    pub(crate) archive: ArchiveState,
    /// Archive changes not saved yet, saved one after another in click order.
    pub(super) archive_ops: VecDeque<ArchiveOp>,
    /// Saves the front of `archive_ops`.
    pub(super) archive_save: Option<Task<()>>,
    /// Issues finished since the app started (new results for the Companion's alerts).
    pub(crate) finished_count: u64,
    /// Issues that continue an earlier run (failed issues queued again, stopped runs), taken
    /// before the rest of the queue. Saved in `resume.json` on every change.
    pub(crate) retries: BTreeMap<u64, RetryRequest>,
    /// Coalesces saves of `retries`, so the newest map lands last.
    pub(super) retries_saves: CoalescedSave<BTreeMap<u64, RetryRequest>>,
    /// Active background save of `resume.json`.
    pub(super) retries_save: Option<Task<()>>,
    /// Set through [`Self::set_manual_tests`], which keeps `manual_test_texts` in step.
    pub(crate) manual_tests: ManualTestList,
    /// Display text of `manual_tests`, built once per load and reused on every render.
    pub(crate) manual_test_texts: Vec<ManualTestText>,
    /// Manual test edits not saved yet, applied one after another in click order.
    manual_test_ops: VecDeque<ManualTestOp>,
    /// Saves the front of `manual_test_ops`.
    manual_test_save: Option<Task<()>>,
    pub(crate) error: Option<String>,
    /// Why the last Play stopped right away; kept until the next Play or a queue change.
    pub(crate) stop_notice: Option<StopReason>,
    /// When each run that waits for a provider retries.
    pub(crate) retry_due: RetrySchedule,
    pub(crate) repo: Option<RepoInfo>,
    /// Edited workflow prompt from `workflow.md` (`None` = built-in default).
    pub(crate) workflow: Option<String>,
    /// Bumped on every visible change (cheap fingerprint for the Remote Companion).
    pub(crate) revision: u64,
    /// The one retry timer, for the earliest entry of `retry_due`, with its due time.
    pub(super) retry_task: Option<(u64, Task<()>)>,
    loading: bool,
    /// The Pilot view asked for the queue before the settings were loaded.
    pub(crate) queue_on_load: bool,
}

impl EventEmitter<PilotChanged> for PilotProject {}

impl std::fmt::Debug for PilotProject {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PilotProject")
            .field("project", &self.project)
            .field("fleet", &self.fleet)
            .finish_non_exhaustive()
    }
}

impl PilotProject {
    pub const fn settings(&self) -> Option<&PilotSettings> {
        self.settings.as_ref()
    }

    pub fn manual_tests_path(&self) -> PathBuf {
        self.store.manual_tests_path()
    }

    pub const fn manual_tests(&self) -> &ManualTestList {
        &self.manual_tests
    }

    pub(crate) fn new(project: PathBuf) -> Self {
        let store = PilotStore::for_project(&project);
        let left_behind = LeftBehind::new(&store);
        Self {
            project,
            store,
            settings: None,
            settings_error: None,
            load_problem: None,
            unsaved_settings: None,
            settings_saves: CoalescedSave::new(),
            settings_save: None,
            fleet: FleetState::new(1),
            queue: Vec::new(),
            queue_loading: false,
            queue_loaded_at: None,
            runs: BTreeMap::new(),
            left_behind,
            limits: SharedLimits::default(),
            published_waits: Vec::new(),
            results: Vec::new(),
            archive: ArchiveState::NotLoaded,
            archive_ops: VecDeque::new(),
            archive_save: None,
            finished_count: 0,
            retries: BTreeMap::new(),
            retries_saves: CoalescedSave::new(),
            retries_save: None,
            manual_tests: ManualTestList::default(),
            manual_test_texts: Vec::new(),
            manual_test_ops: VecDeque::new(),
            manual_test_save: None,
            error: None,
            stop_notice: None,
            retry_due: RetrySchedule::default(),
            repo: None,
            workflow: None,
            revision: 0,
            retry_task: None,
            loading: false,
            queue_on_load: false,
        }
    }

    /// Marks a visible change.
    pub(crate) fn changed(&mut self, cx: &mut Context<'_, Self>) {
        self.record_runs(cx);
        self.revision = self.revision.wrapping_add(1);
        cx.emit(PilotChanged);
        cx.notify();
    }

    /// Loads settings, results, and the manual test list once (first open).
    pub(crate) fn ensure_loaded(&mut self, cx: &Context<'_, Self>) {
        if self.settings.is_some() || self.loading {
            return;
        }
        self.loading = true;
        let store = self.store.clone();
        let project = self.project.clone();
        let task = cx.background_executor().spawn(async move {
            (
                // New projects get the detected template; unchanged templates follow updates.
                load_synced_settings(&store, &project, &UserTemplates::default_path()),
                store.load_results(),
                store.load_manual_tests(),
                store.load_workflow(),
                store.load_resume_points(),
                store.load_left_behind(),
            )
        });
        cx.spawn(async move |this, cx| {
            let (settings, results, tests, workflow, resume, left_behind) = task.await;
            let _ = this.update(cx, |pilot, cx| {
                pilot.loading = false;
                match settings {
                    Ok(settings) => pilot.settings = Some(settings),
                    Err(err) => {
                        pilot.settings = Some(PilotSettings::default());
                        pilot.settings_error = Some(err.to_string());
                        pilot.error = Some(err.to_string());
                    }
                }
                let problem = &mut pilot.load_problem;
                pilot.results = or_note(results, problem);
                pilot.workflow = or_note(workflow, problem);
                let tests = or_note(tests, problem);
                pilot.set_manual_tests(tests);
                // Runs stopped before a restart continue on the next Play.
                match resume {
                    Ok(points) => {
                        for (issue, point) in points {
                            pilot.retries.entry(issue).or_insert(point);
                        }
                    }
                    Err(err) => tracing::warn!(%err, "Could not read the Pilot resume points"),
                }
                match left_behind {
                    Ok(issues) => pilot.left_behind.issues = issues,
                    Err(err) => tracing::warn!(%err, "Could not read the ended Pilot runs"),
                }
                // The Pilot view is open and waited for the settings: show the queue now.
                // Without a ready `gh` the load records why, so the reason is shown.
                if std::mem::take(&mut pilot.queue_on_load) && pilot.is_idle() {
                    pilot.refresh_queue(cx);
                }
                pilot.changed(cx);
            });
        })
        .detach();
    }

    /// Saves settings (in memory now, serialized and coalesced on disk in the background).
    pub(crate) fn save_settings(&mut self, settings: PilotSettings, cx: &mut Context<'_, Self>) {
        if self.settings.as_ref() == Some(&settings) {
            return;
        }
        let to_save = settings.clone();
        self.settings = Some(settings);
        self.settings_error = None;
        if let Some(next) = self.settings_saves.enqueue(to_save) {
            self.start_settings_save(next, cx);
        }
        self.sync_max_parallel(cx);
        self.changed(cx);
    }

    /// `true` while a change is not on disk yet.
    pub(crate) const fn has_unsaved_changes(&self) -> bool {
        self.loading
            || self.settings_save.is_some()
            || self.archive_save.is_some()
            || self.retries_save.is_some()
            || self.manual_test_save.is_some()
    }

    /// `true` while the Pilot is stopped and nothing runs.
    pub(crate) fn is_idle(&self) -> bool {
        !self.fleet.is_active()
    }

    /// Tells the coordinator the "parallel issues" setting when it changed (raising it while
    /// running picks more issues; lowering it never stops a run).
    fn sync_max_parallel(&mut self, cx: &mut Context<'_, Self>) {
        let Some(want) = self
            .settings
            .as_ref()
            .map(|settings| u8::try_from(settings.max_parallel()).unwrap_or(MAX_PARALLEL))
        else {
            return;
        };
        if want == self.fleet.max_parallel() {
            return;
        }
        let actions = self.fleet.apply(FleetEvent::SetMaxParallel(want));
        for action in actions {
            self.run_action(action, cx);
        }
    }

    /// Writes `settings` on the background executor, then starts the newest queued save if any.
    fn start_settings_save(&mut self, settings: PilotSettings, cx: &Context<'_, Self>) {
        let store = self.store.clone();
        let task = cx
            .background_executor()
            .spawn(async move { store.save_settings(&settings) });
        self.settings_save = Some(cx.spawn(async move |this, cx| {
            let saved = task.await;
            let _ = this.update(cx, |pilot, cx| {
                if let Err(err) = saved {
                    pilot.error = Some(err.to_string());
                    pilot.changed(cx);
                }
                if let Some(next) = pilot.settings_saves.finish() {
                    pilot.start_settings_save(next, cx);
                } else {
                    pilot.settings_save = None;
                }
            });
        }));
    }

    /// Replaces the loaded settings with ones an agent proposed and the user applied. `false`
    /// while the settings are not loaded (nothing is saved then).
    pub fn apply_agent_settings(
        &mut self,
        settings: PilotSettings,
        cx: &mut Context<'_, Self>,
    ) -> bool {
        if self.settings.is_none() {
            return false;
        }
        self.save_settings(settings, cx);
        true
    }

    /// Edits settings in place and saves them.
    pub fn update_settings(
        &mut self,
        edit: impl FnOnce(&mut PilotSettings),
        cx: &mut Context<'_, Self>,
    ) {
        let mut settings = self.settings.clone().unwrap_or_default();
        edit(&mut settings);
        self.save_settings(settings, cx);
    }

    /// `gh` bound to this project, when installed and signed in.
    pub(crate) fn gh(&self, cx: &creso_kit::App) -> Option<GhCli> {
        let binary = SharedGhStatus::cached(cx)?.ready_binary()?.to_path_buf();
        Some(GhCli::new(binary, Some(self.project.clone())))
    }

    /// Why the Pilot cannot be started without the desktop (Companion), if it cannot.
    pub(crate) fn remote_start_blocker(&self, cx: &creso_kit::App) -> Option<&'static str> {
        if let Some(blocker) = self.play_blocker(cx) {
            return Some(blocker);
        }
        let confirmed = self
            .settings
            .as_ref()
            .is_some_and(|s| s.full_auto_confirmed);
        (!confirmed).then_some(tr!("pilot.project.confirm_the_full_auto_warning_once"))
    }

    /// Why Play is disabled, if it is.
    pub(crate) fn play_blocker(&self, cx: &creso_kit::App) -> Option<&'static str> {
        if !PilotHub::enabled(cx) {
            return Some(tr!("pilot.project.turned_off"));
        }
        let Some(settings) = self.settings.as_ref() else {
            return Some(tr!("pilot.project.loading_the_pilot_settings"));
        };
        if settings.providers.is_empty() {
            return Some(tr!("pilot.project.add_at_least_one_provider_in"));
        }
        if self.gh(cx).is_none() {
            return Some(tr!("pilot.project.the_github_cli_gh_must_be"));
        }
        None
    }

    /// Feeds an event to the coordinator and runs the resulting actions.
    pub(crate) fn dispatch(&mut self, event: FleetEvent, cx: &mut Context<'_, Self>) {
        if event == FleetEvent::Play {
            if !PilotHub::enabled(cx) {
                return;
            }
            self.stop_notice = None;
        }
        // Settings loaded since the last event: the coordinator uses the current limit.
        self.sync_max_parallel(cx);
        tracing::info!(?event, mode = ?self.fleet.mode(), "Creso Pilot event");
        let actions = self.fleet.apply(event);
        tracing::info!(mode = ?self.fleet.mode(), ?actions, "Creso Pilot actions");
        for action in actions {
            self.run_action(action, cx);
        }
        self.publish_limit_waits(cx);
        self.changed(cx);
    }

    /// Loads the queue for display without starting anything (view open, Refresh). Marks the
    /// Pilot changed so the loading state (or why it could not load) shows at once, also in the
    /// Companion.
    pub(crate) fn refresh_queue(&mut self, cx: &mut Context<'_, Self>) {
        if self.queue_loading {
            return;
        }
        self.load_queue(false, cx);
        self.changed(cx);
    }

    /// Loads the queue because the Companion asked. Only while idle or paused: while running,
    /// the state machine loads the queue itself and is not disturbed.
    pub(crate) fn refresh_for_remote(&mut self, cx: &mut Context<'_, Self>) {
        if !matches!(self.fleet.mode(), FleetMode::Idle | FleetMode::Paused) {
            return;
        }
        if self.settings.is_none() {
            self.queue_on_load = true;
            self.ensure_loaded(cx);
            return;
        }
        self.refresh_queue(cx);
    }

    /// Replaces the manual test list and rebuilds its display text.
    fn set_manual_tests(&mut self, list: ManualTestList) {
        self.manual_test_texts = manual_test_texts(&list);
        self.manual_tests = list;
    }

    /// Applies a change to the manual test list file (re-read first, so edits made in the
    /// editor are kept) and shows the result. Rapid edits run one after another in order.
    pub(crate) fn edit_manual_tests(&mut self, op: ManualTestOp, cx: &Context<'_, Self>) {
        self.manual_test_ops.push_back(op);
        if self.manual_test_save.is_none() {
            self.save_next_manual_test_op(cx);
        }
    }

    /// Runs the oldest queued manual test edit; the next one starts when it is done.
    fn save_next_manual_test_op(&mut self, cx: &Context<'_, Self>) {
        let Some(op) = self.manual_test_ops.pop_front() else {
            self.manual_test_save = None;
            return;
        };
        let store = self.store.clone();
        let task = cx
            .background_executor()
            .spawn(async move { store.update_manual_tests(&op) });
        self.manual_test_save = Some(cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |pilot, cx| {
                match result {
                    Ok(list) => pilot.set_manual_tests(list),
                    Err(err) => pilot.error = Some(err.to_string()),
                }
                pilot.changed(cx);
                pilot.save_next_manual_test_op(cx);
            });
        }));
    }

    /// Re-reads the manual test list (view opened; the file may have been edited).
    pub fn reload_manual_tests(&self, cx: &Context<'_, Self>) {
        if self.settings.is_none() {
            return;
        }
        let store = self.store.clone();
        let task = cx
            .background_executor()
            .spawn(async move { store.load_manual_tests() });
        cx.spawn(async move |this, cx| {
            let list = task.await;
            let _ = this.update(cx, |pilot, cx| match list {
                Ok(list) if pilot.manual_tests != list => {
                    pilot.set_manual_tests(list);
                    pilot.changed(cx);
                }
                Ok(_) => {}
                Err(err) => {
                    pilot.error = Some(err.to_string());
                    pilot.changed(cx);
                }
            });
        })
        .detach();
    }
}

/// What was loaded, or nothing with the first reason in `problem`.
fn or_note<T: Default>(loaded: Result<T, StoreError>, problem: &mut Option<String>) -> T {
    loaded.unwrap_or_else(|err| {
        tracing::warn!(%err, "Could not read a file of Creso Pilot");
        problem.get_or_insert_with(|| err.to_string());
        T::default()
    })
}

#[cfg(test)]
mod tests {
    use super::{StoreError, or_note};

    #[test]
    fn unreadable_files_load_empty_and_the_first_reason_is_kept() {
        let unreadable = |reason: &str| StoreError::Io(std::io::Error::other(reason.to_owned()));
        let mut problem = None;
        assert_eq!(or_note(Ok(vec![1]), &mut problem), [1]);
        assert_eq!(problem, None);

        let results: Vec<u8> = or_note(Err(unreadable("first")), &mut problem);
        assert_eq!(results.len(), 0);
        let archive: Vec<u8> = or_note(Err(unreadable("second")), &mut problem);
        assert_eq!(archive.len(), 0);
        let problem = problem.unwrap_or_default();
        assert!(problem.contains("first"), "{problem}");
    }
}
