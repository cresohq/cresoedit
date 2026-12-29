//! How events of a subagent session reach the delegating chat, and how that chat's actions
//! (Stop, closing the chat) reach the subagent.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use tracing::info;

use super::ChildLink;
use super::book::DelegationBook;
use super::card::{mirror_call, rename_launch};
use super::control::release_session;
use super::finish::finish;
use super::host::{DelegationHost, DelegationSession, Timer};
use super::permission::{route_permission, show, surface_prompt_of};
use crate::creso_mcp::delegation::{DelegationStatus, start_error};
use crate::{
    AgentEvent, AgentRunState, LocalSessionId, extract_usage_limit_notice,
    last_non_empty_assistant_text, place_in_launch_message,
};

/// What a subagent event changed that the delegating chat shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChildChange {
    /// The session is connected, with these effort options (id and current value).
    Connected(BTreeMap<String, String>),
    /// A tool call started or changed.
    ToolCall(String),
    /// The subagent asks for permission.
    Permission,
}

/// What `event` may change in a delegating chat, checked only while delegated runs exist.
#[must_use]
pub fn child_change(book: Option<&DelegationBook>, event: &AgentEvent) -> Option<ChildChange> {
    if book.is_none_or(|book| book.running() == 0) {
        return None;
    }
    match event {
        AgentEvent::Connected { config_options, .. } => {
            let efforts = config_options
                .iter()
                .filter(|option| option.is_thought_option() && !option.is_model_option())
                .map(|option| (option.id.clone(), option.current_value.clone()));
            Some(ChildChange::Connected(efforts.collect()))
        }
        AgentEvent::ToolCallUpdated { tool_call, .. } => {
            Some(ChildChange::ToolCall(tool_call.call_id.clone()))
        }
        AgentEvent::PermissionRequested { .. } => Some(ChildChange::Permission),
        _ => None,
    }
}

/// The link of hidden subagent session `local_id`, when it runs a delegated subtask.
fn child_link<'a, H: DelegationHost>(
    host: &'a H,
    project: &Path,
    local_id: LocalSessionId,
) -> Option<&'a ChildLink> {
    host.session(project, local_id)?.delegation().child.as_ref()
}

/// Whether session `local_id` runs a delegated subtask.
pub fn is_child<H: DelegationHost>(host: &H, project: &Path, local_id: LocalSessionId) -> bool {
    child_link(host, project, local_id).is_some()
}

/// Shows what an event of session `local_id` changed in the delegating chat, when the session
/// is a subagent.
pub fn mirror_child_change<H: DelegationHost>(
    host: &mut H,
    project: &Path,
    local_id: LocalSessionId,
    change: &ChildChange,
) {
    let Some(child) = host.session(project, local_id) else {
        return;
    };
    let Some(link) = child.delegation().child.as_ref() else {
        return;
    };
    let parent_chat_id = link.parent_chat_id.clone();
    match change {
        ChildChange::Connected(efforts) => {
            let run_id = link.run_id;
            confirm_effort(host, project, local_id, run_id, efforts);
        }
        ChildChange::ToolCall(call_id) => {
            let mirrored = child
                .messages()
                .iter()
                .rev()
                .flat_map(|message| message.tool_calls.iter())
                .find(|call| call.call_id == *call_id)
                .map(|call| mirror_call(call, &link.launch_call_id));
            if let Some(call) = mirrored
                && let Some(parent) = host.chat_mut(project, &parent_chat_id)
            {
                // `None` means the card's message is gone; the call has nowhere to show.
                let _ = place_in_launch_message(parent.messages_mut(), call);
            }
        }
        ChildChange::Permission => {
            let request = child
                .permission()
                .map(|request| route_permission(request, local_id, &link.agent));
            if let Some(request) = request
                && let Some(parent) = host.chat_mut(project, &parent_chat_id)
                && parent.permission().is_none()
            {
                show(parent, request);
            }
        }
    }
}

/// Stops naming the effort of run `run_id` when its session did not take it: `efforts` are the
/// session's effort options, and it runs with the provider's default.
fn confirm_effort<H: DelegationHost>(
    host: &mut H,
    project: &Path,
    local_id: LocalSessionId,
    run_id: u64,
    efforts: &BTreeMap<String, String>,
) {
    let refused = host
        .book()
        .and_then(|book| book.run(run_id))
        .and_then(|run| run.target.effort.as_ref())
        .is_some_and(|effort| efforts.get(&effort.option) != Some(&effort.value));
    if !refused {
        return;
    }
    let Some(run) = host.book_mut().run_mut(run_id) else {
        return;
    };
    run.target.effort = None;
    let agent = run.target.label();
    let chat_id = run.parent_chat_id.clone();
    let launch_call_id = run.launch_call_id.clone();
    info!(run_id, agent = %agent, "The subagent runs with the provider's default effort");
    if let Some(parent) = host.chat_mut(project, &chat_id) {
        rename_launch(parent.messages_mut(), &launch_call_id, &agent);
    }
    if let Some(child) = host.session_mut(project, local_id)
        && let Some(link) = child.delegation_mut().child.as_mut()
    {
        link.agent = agent;
    }
}

/// Ends the run of subagent session `local_id` after its turn ended. Returns whether it was
/// a subagent session.
pub fn finish_child_turn<H: DelegationHost>(
    host: &mut H,
    project: &Path,
    local_id: LocalSessionId,
    cancelled: bool,
) -> bool {
    let Some(run_id) = child_link(host, project, local_id).map(|link| link.run_id) else {
        return false;
    };
    let error = host.session(project, local_id).and_then(|child| {
        if child.run_state() == AgentRunState::Error {
            return child.last_error().map(str::to_owned);
        }
        // Some CLIs end the turn normally with a usage-limit notice as the answer.
        last_non_empty_assistant_text(child.messages())
            .and_then(extract_usage_limit_notice)
            .map(str::to_owned)
    });
    let (status, error) = match (cancelled, error) {
        (true, _) => (
            DelegationStatus::Cancelled,
            Some(String::from("The subagent's turn was cancelled.")),
        ),
        (false, Some(error)) => (DelegationStatus::Failed, Some(error)),
        (false, None) => (DelegationStatus::Completed, None),
    };
    finish(host, run_id, status, error);
    true
}

/// Ends the run of subagent session `local_id` after an error or exit. Returns whether it
/// was a subagent session.
pub fn fail_child<H: DelegationHost>(
    host: &mut H,
    project: &Path,
    local_id: LocalSessionId,
    error: &str,
) -> bool {
    let Some(run_id) = child_link(host, project, local_id).map(|link| link.run_id) else {
        return false;
    };
    finish(
        host,
        run_id,
        DelegationStatus::Failed,
        Some(start_error(error)),
    );
    release_session(host, run_id);
    true
}

/// Cancels the runs in `project` whose delegating chat or subagent session is gone, for
/// example after the chat was closed. Free while no run is going on.
pub fn cancel_orphans<H: DelegationHost>(host: &mut H, project: &Path) {
    let Some(book) = host.book() else {
        return;
    };
    let orphans = book.orphaned_runs(project, |chat, child| {
        host.session(project, child).is_some() && host.chat(project, chat).is_some()
    });
    cancel(host, orphans, "The delegating chat was closed.");
    let Some(book) = host.book() else {
        return;
    };
    let live: BTreeSet<String> = book
        .chats_with_results(project)
        .into_iter()
        .filter(|chat| host.chat(project, chat).is_some())
        .collect();
    let closed = host
        .book_mut()
        .remove_closed(project, |chat| live.contains(chat));
    for (id, _) in &closed {
        host.clear_timer(Timer::Session(*id));
    }
    for (_, child) in closed {
        host.discard(child);
    }
}

fn cancel<H: DelegationHost>(host: &mut H, runs: Vec<u64>, reason: &str) {
    for run_id in runs {
        finish(
            host,
            run_id,
            DelegationStatus::Cancelled,
            Some(reason.to_owned()),
        );
    }
}

/// Cancels the runs that chat session `local_id` still waited on when its turn ended.
pub fn end_foreground_runs<H: DelegationHost>(
    host: &mut H,
    project: &Path,
    local_id: LocalSessionId,
) {
    let Some(book) = host.book().filter(|book| book.running() > 0) else {
        return;
    };
    let Some(parent) = host.session(project, local_id) else {
        return;
    };
    let runs = book
        .runs
        .iter()
        .filter(|run| !run.background && run.belongs_to(project, parent.chat_id()))
        .map(|run| run.run_id)
        .collect();
    cancel(host, runs, "The delegating turn ended.");
    // Completing a parent turn clears its approval bar.
    surface_prompt_of(host, project, local_id);
}

/// Cancels every run that chat session `local_id` started (its turn was stopped or its
/// process ended).
pub fn cancel_runs_of<H: DelegationHost>(host: &mut H, project: &Path, local_id: LocalSessionId) {
    let Some(book) = host.book() else {
        return;
    };
    let Some(chat_id) = host
        .session(project, local_id)
        .filter(|session| session.delegation().child.is_none())
        .map(|session| session.chat_id().to_owned())
    else {
        return;
    };
    let runs = book.runs_of_chat(project, &chat_id);
    host.book_mut().silence(project, &chat_id);
    if let Some(session) = host.session_mut(project, local_id) {
        session.delegation_mut().wake = None;
    }
    cancel(host, runs, "The delegating chat stopped its turn.");
}

/// Stops the run shown by card `launch_call_id` in chat session `local_id`.
pub fn stop_run<H: DelegationHost>(
    host: &mut H,
    project: &Path,
    local_id: LocalSessionId,
    launch_call_id: &str,
) {
    let run = host.book().and_then(|book| {
        let chat_id = host.session(project, local_id)?.chat_id();
        book.run_of_launch(project, chat_id, launch_call_id)
    });
    cancel(host, run.into_iter().collect(), "Stopped by the user.");
}
