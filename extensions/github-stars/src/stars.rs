//! The extension's state and the background worker that reads remotes and star counts.
//!
//! The host only keeps this process running while the status item is visible, so the worker
//! never runs for a hidden badge. It reads the project's remotes once per project and again
//! before every refresh (they may have changed), and asks `gh` for the count when
//! [`StarTracker`] says it is due. After every change it asks the host to render again.

use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use creso_extension_api::ui::{Activation, Event, HostAction, ViewModel};

use crate::badge::StarsBadge;
use crate::cache;
use crate::fetch::{self, Location, Remotes, StarsFailure, Tools};
use crate::remote::select_repository;
use crate::run::Cancel;
use crate::tracker::{FetchTicket, StarTracker};

/// Manifest id of the status item.
pub(crate) const VIEW: &str = "stars";
/// First pause before reading unanswered remotes again; doubles up to [`MAX_RETRY`].
const FIRST_RETRY: Duration = Duration::from_mins(1);
const MAX_RETRY: Duration = Duration::from_mins(10);

#[derive(Debug, Default)]
struct State {
    tracker: StarTracker,
    location: Option<Location>,
    /// Bumped for every project change; work for an older project is dropped.
    project: u64,
    /// The project whose remotes were read, so its repository is known.
    resolved: Option<u64>,
    /// Stops the running command when the project changes or the badge is hidden.
    running: Option<Cancel>,
    /// When to read the remotes again after the host did not answer, and how often it failed.
    retry: Option<(Instant, u32)>,
    /// Where the counts are kept between runs.
    cache: Option<PathBuf>,
}

impl State {
    fn cancel_running(&mut self) {
        if let Some(cancel) = self.running.take() {
            cancel.cancel();
        }
    }
}

/// Shared between the request handler and the worker.
#[derive(Debug, Clone, Default)]
pub(crate) struct Stars {
    state: Arc<Mutex<State>>,
    wake: Option<Sender<()>>,
}

/// One step of the worker, with the flag that stops it.
enum Job {
    /// Read the remotes of a new project.
    Resolve(Location, u64, Cancel),
    /// Read the remotes again, then the count.
    Fetch(Location, FetchTicket, u64, Cancel),
    /// Nothing to do until woken or until the next refresh is due.
    Wait(Option<std::time::Duration>),
}

impl Stars {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Loads the counts saved in `cache` and starts the worker; `refresh` asks the host to
    /// render after each change.
    pub(crate) fn start(
        &mut self,
        tools: Tools,
        cache: Option<PathBuf>,
        refresh: impl Fn() + Send + 'static,
    ) {
        {
            let mut state = self.state();
            if let Some(path) = &cache {
                cache::load(path, &mut state.tracker, Instant::now());
            }
            state.cache = cache;
        }
        let (wake, woken) = mpsc::channel();
        self.wake = Some(wake);
        let worker = self.clone();
        let spawned = std::thread::Builder::new()
            .name("github-stars".into())
            .spawn(move || worker.work(&tools, &refresh, &woken));
        if spawned.is_err() {
            self.wake = None;
        }
    }

    fn wake(&self) {
        if let Some(wake) = &self.wake {
            let _ = wake.send(());
        }
    }

    /// Applies host events.
    pub(crate) fn apply(&self, events: Vec<Event>) {
        let mut state = self.state();
        for event in events {
            match event {
                Event::Project { root, remote, .. } => {
                    state.cancel_running();
                    state.location = root.and_then(|root| Location::parse(&root, remote));
                    state.project = state.project.wrapping_add(1);
                    state.resolved = None;
                    state.retry = None;
                    state.tracker.set_repo(None);
                }
                Event::Visibility { view, visible, .. }
                    if view == VIEW && state.tracker.set_visible(visible) =>
                {
                    state.cancel_running();
                }
                // Other views, topics this view does not subscribe to, and events of newer hosts.
                _ => {}
            }
        }
        drop(state);
        self.wake();
    }

    /// The status item: hidden outside a GitHub project and until the remotes were read.
    pub(crate) fn render(&self) -> ViewModel {
        let state = self.state();
        let Some(repo) = state.tracker.repo() else {
            return ViewModel::Hidden;
        };
        state
            .tracker
            .display()
            .map_or(ViewModel::Hidden, |display| {
                let badge = StarsBadge::new(repo, display);
                ViewModel::Status {
                    label: badge.label,
                    tooltip: Some(truncate(&badge.tooltip, creso_extension_api::ui::MAX_TEXT)),
                }
            })
    }

    /// The answer to a click: opens the repository's page, or shows the tooltip text in a
    /// CresoEdit that cannot open pages for extensions (4.4.0 and older).
    pub(crate) fn activate(&self, opens_urls: bool) -> Activation {
        let mut activation = Activation::new();
        if opens_urls {
            activation.action = self
                .state()
                .tracker
                .repo()
                .map(|repo| HostAction::OpenUrl { url: repo.url() });
        } else if let ViewModel::Status { tooltip, .. } = self.render() {
            activation.message = tooltip;
        }
        activation
    }

    fn next_job(&self) -> Job {
        let mut state = self.state();
        let project = state.project;
        let Some(location) = state.location.clone() else {
            return Job::Wait(None);
        };
        let now = Instant::now();
        let retry_due = state.retry.is_some_and(|(at, _)| at <= now);
        if state.resolved != Some(project) || retry_due {
            let cancel = Cancel::default();
            state.running = Some(cancel.clone());
            return Job::Resolve(location, project, cancel);
        }
        if let Some(ticket) = state.tracker.start(now) {
            let cancel = Cancel::default();
            state.running = Some(cancel.clone());
            return Job::Fetch(location, ticket, project, cancel);
        }
        let retry_in = state.retry.map(|(at, _)| at.saturating_duration_since(now));
        Job::Wait(match (state.tracker.next_due_in(now), retry_in) {
            (Some(due), Some(retry)) => Some(due.min(retry)),
            (due, retry) => due.or(retry),
        })
    }

    /// Runs until the process ends or the request handler is gone.
    fn work(&self, tools: &Tools, refresh: &dyn Fn(), woken: &Receiver<()>) {
        loop {
            match self.next_job() {
                Job::Wait(None) => {
                    if woken.recv().is_err() {
                        return;
                    }
                }
                Job::Wait(Some(wait)) => {
                    if woken.recv_timeout(wait) == Err(RecvTimeoutError::Disconnected) {
                        return;
                    }
                }
                Job::Resolve(location, project, cancel) => {
                    let remotes = fetch::remote_settings(tools, &location, &cancel);
                    self.resolved(project, &cancel, &remotes);
                    refresh();
                }
                Job::Fetch(location, ticket, project, cancel) => {
                    self.fetch(tools, &location, &ticket, project, &cancel);
                    refresh();
                }
            }
        }
    }

    /// Takes the remotes read for `project`. An unanswered read is tried again later, with
    /// growing pauses; the badge stays hidden meanwhile.
    fn resolved(&self, project: u64, cancel: &Cancel, remotes: &Remotes) {
        let mut state = self.state();
        if state.project != project || cancel.is_cancelled() {
            return;
        }
        state.running = None;
        state.resolved = Some(project);
        match remotes {
            Remotes::Read(settings) => {
                state.retry = None;
                state.tracker.set_repo(select_repository(settings));
            }
            Remotes::Missing => {
                state.retry = None;
                state.tracker.set_repo(None);
            }
            Remotes::Unreachable => {
                let failures = state
                    .retry
                    .map_or(1, |(_, failures)| failures.saturating_add(1));
                let pause = FIRST_RETRY
                    .saturating_mul(1 << failures.saturating_sub(1).min(4))
                    .min(MAX_RETRY);
                state.retry = Some((Instant::now() + pause, failures));
            }
        }
    }

    /// Checks that the remotes still name the repository, then reads its count. When the
    /// remotes cannot be read, the repository stays and the refresh counts as offline.
    fn fetch(
        &self,
        tools: &Tools,
        location: &Location,
        ticket: &FetchTicket,
        project: u64,
        cancel: &Cancel,
    ) {
        let current = match fetch::remote_settings(tools, location, cancel) {
            Remotes::Read(settings) => Some(select_repository(&settings)),
            Remotes::Missing => Some(None),
            Remotes::Unreachable => None,
        };
        let result = match &current {
            Some(Some(repo)) if *repo == ticket.repo => fetch::star_count(tools, repo, cancel),
            Some(_) => None,
            None => Some(Err(StarsFailure::Offline)),
        };
        let mut state = self.state();
        if state.project != project || cancel.is_cancelled() {
            return;
        }
        state.running = None;
        let now = Instant::now();
        match (current, result) {
            (Some(repo), _) if repo.as_ref() != Some(&ticket.repo) => {
                state.tracker.set_repo(repo);
            }
            (_, Some(result)) => {
                let succeeded = result.is_ok();
                state.tracker.finish(ticket.id, result, now);
                if succeeded && let Some(path) = &state.cache {
                    cache::save(path, &state.tracker, now);
                }
            }
            (_, None) => {}
        }
    }
}

fn truncate(text: &str, max: usize) -> String {
    if text.len() <= max {
        return text.to_owned();
    }
    let mut end = max.saturating_sub(3);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}...", text.get(..end).unwrap_or_default())
}

#[cfg(test)]
mod tests;
