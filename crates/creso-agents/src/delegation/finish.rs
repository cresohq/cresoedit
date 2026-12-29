//! Ending a run: its result, its card, what waits for it, and whether its session stays open.

use std::collections::BTreeMap;
use std::time::Duration;

use serde_json::json;
use tracing::info;

use super::book::{RunEntry, child_result, outcome};
use super::card::finish_launch;
use super::control::{queue_wake, release_session};
use super::history::{LIFETIME, titles};
use super::host::{DelegationHost, DelegationSession, Timer};
use super::permission::{clear_routed, surface_waiting};
use super::retry::{AfterFailure, after_failure};
use crate::creso_mcp::delegation::{DelegationOutcome, DelegationStatus};

/// Handles a timer set through [`DelegationHost::set_timer`].
pub fn on_timer<H: DelegationHost>(host: &mut H, timer: Timer) {
    match timer {
        Timer::Run(run_id) => {
            let limit = host
                .book()
                .and_then(|book| book.run(run_id))
                .map_or(Duration::ZERO, |run| run.limit);
            finish(
                host,
                run_id,
                DelegationStatus::TimedOut,
                Some(format!(
                    "The subagent ran longer than the time limit ({} min) and was stopped.",
                    limit.as_secs() / 60
                )),
            );
        }
        Timer::Session(run_id) => release_session(host, run_id),
        Timer::Wait(wait) => {
            let titles = running_titles(host);
            let now = host.now();
            host.book_mut()
                .answer_wait(wait, now, &|run| titles_of(&titles, run));
            host.clear_timer(timer);
        }
    }
}

/// Titles of the tool calls a run made so far.
pub(super) fn run_titles<H: DelegationHost>(host: &H, run: &RunEntry) -> Vec<String> {
    let messages = host
        .session(&run.project, run.child)
        .and_then(|session| session.messages().get(run.first_message..))
        .unwrap_or_default();
    titles(messages.iter().flat_map(|message| &message.tool_calls))
}

/// [`run_titles`] of every run going on.
pub(super) fn running_titles<H: DelegationHost>(host: &H) -> BTreeMap<u64, Vec<String>> {
    host.book().map_or_default(|book| {
        book.runs
            .iter()
            .map(|run| (run.run_id, run_titles(host, run)))
            .collect()
    })
}

/// The entry of `run` in what [`running_titles`] collected.
pub(super) fn titles_of(titles: &BTreeMap<u64, Vec<String>>, run: &RunEntry) -> Vec<String> {
    titles.get(&run.run_id).cloned().unwrap_or_default()
}

/// Completes one turn. Only successful sessions remain available for follow-ups.
// Every crate that calls it would get a copy of its own without this.
#[inline(never)]
pub(super) fn finish<H: DelegationHost>(
    host: &mut H,
    run_id: u64,
    status: DelegationStatus,
    error: Option<String>,
) {
    if host.book().is_none() {
        return;
    }
    let (status, error) = match after_failure(host, run_id, status, error) {
        AfterFailure::End(status, error) => (status, error),
        AfterFailure::Retried => return,
    };
    let Some(entry) = host.book_mut().take(run_id) else {
        return;
    };
    let time = host.time();
    let retain = host
        .session(&entry.project, entry.child)
        .is_some_and(|child| child.is_connected() && !child.keeps_alive(time));
    let mut outcome = run_outcome(host, &entry, status, error);
    info!(run_id, status = status.as_str(), "Delegated subagent ended");
    let project = entry.project.clone();
    let chat = entry.parent_chat_id.clone();
    let child_id = entry.child;
    let wake_enabled = host
        .chat(&project, &chat)
        .is_some_and(|parent| parent.delegation().enabled)
        && host
            .settings()
            .is_some_and(|settings| settings.is_active() && settings.wake_on_finish);
    show_end(host, &entry, &outcome);
    host.clear_timer(Timer::Run(run_id));
    let titles = running_titles(host);
    let now = host.now();
    let book = host.book_mut();
    book.overlap(&entry, &mut outcome);
    let waits = book.wait_ids();
    let wake = book.complete(entry, outcome, wake_enabled, now, &|run| {
        titles_of(&titles, run)
    });
    let answered: Vec<_> = waits.into_iter().filter(|id| !book.waiting(*id)).collect();
    for wait in answered {
        host.clear_timer(Timer::Wait(wait));
    }
    surface_waiting(host, &project, &chat);
    if let Some(wake) = wake {
        queue_wake(host, &project, &chat, wake);
    }
    if status != DelegationStatus::Completed {
        host.discard(child_id);
    } else if retain {
        host.set_timer(Timer::Session(run_id), LIFETIME);
    } else {
        release_session(host, run_id);
    }
    if let Some(local_id) = host.chat(&project, &chat).map(DelegationSession::local_id) {
        host.run_ended(&project, local_id);
    }
    host.changed(&project);
}

/// What the run returned, with its measurements.
fn run_outcome<H: DelegationHost>(
    host: &H,
    entry: &RunEntry,
    status: DelegationStatus,
    error: Option<String>,
) -> DelegationOutcome {
    let child = host.session(&entry.project, entry.child);
    let messages = child
        .and_then(|session| session.messages().get(entry.first_message..))
        .unwrap_or_default();
    let result = child.map_or_else(Default::default, |s| child_result(messages, s.cwd()));
    let mut outcome = outcome(&entry.target, status, result, error);
    let details = &mut outcome.details;
    details.run_id = entry.run_id;
    details.read_only = entry.read_only;
    details.note.clone_from(&entry.fallback.note);
    details.tool_calls = run_titles(host, entry);
    details.duration_seconds = host
        .now()
        .saturating_duration_since(entry.started)
        .as_secs();
    if let Some(usage) = child.map(DelegationSession::usage) {
        let tokens = usage.total_tokens().saturating_sub(entry.initial_tokens);
        let cost = usage.cost.as_ref().map(|cost| {
            json!({"amount":(cost.amount-entry.initial_cost).max(0.0),"currency":cost.currency})
        });
        if tokens > 0 || cost.is_some() {
            details.usage = Some(json!({"tokens":tokens,"cost":cost}));
        }
    }
    outcome
}

/// Shows on the card in the delegating chat how the run ended.
fn show_end<H: DelegationHost>(host: &mut H, entry: &RunEntry, outcome: &DelegationOutcome) {
    if let Some(child) = host.session_mut(&entry.project, entry.child) {
        child.set_permission(None);
    }
    let Some(parent) = host.chat_mut(&entry.project, &entry.parent_chat_id) else {
        return;
    };
    let delegation = parent.delegation_mut();
    delegation.active = delegation.active.saturating_sub(1);
    finish_launch(parent.messages_mut(), &entry.launch_call_id, outcome);
    clear_routed(parent, entry.child);
    let parent_id = parent.local_id();
    host.save(&entry.project, parent_id);
}
