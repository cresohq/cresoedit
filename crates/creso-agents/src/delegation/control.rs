//! Acting on earlier runs: status, waits, stops, follow-ups, open sessions, and wake messages.
//! The tools operate only on runs owned by the requesting project and chat.

use std::path::Path;
use std::time::Duration;

use creso_core::agent_delegation::AgentDelegationSettings;

use super::book::{RunEntry, RunFallback, same_account};
use super::card::resume_launch;
use super::finish::{finish, run_titles, running_titles, titles_of};
use super::history::{ENDED, Reply};
use super::host::{DelegationHost, DelegationSession, Timer};
use super::start::record_run;
use super::targets;
use crate::creso_mcp::delegation::{DelegationRequest, DelegationStatus};
use crate::{AgentEvent, LocalSessionId};

pub(super) fn control<H: DelegationHost>(
    host: &mut H,
    project: &Path,
    chat: &str,
    request: DelegationRequest,
    settings: &AgentDelegationSettings,
    reply: Reply,
) -> Result<(), String> {
    let ids = match &request {
        DelegationRequest::Start(_) => return Err("Expected a run id.".into()),
        DelegationRequest::Wait { run_ids, .. } => run_ids.as_slice(),
        DelegationRequest::Cancel(id)
        | DelegationRequest::Status(id)
        | DelegationRequest::Continue { run_id: id, .. } => std::slice::from_ref(id),
    };
    if !host
        .book()
        .is_some_and(|book| ids.iter().all(|id| book.owned(*id, project, chat)))
    {
        return Err("Unknown run in this chat. Start a new task with delegate_task.".into());
    }
    match request {
        DelegationRequest::Start(_) => return Err("Expected a run id.".into()),
        DelegationRequest::Status(id) => send_status(host, id, &reply),
        DelegationRequest::Cancel(id) => {
            finish(
                host,
                id,
                DelegationStatus::Cancelled,
                Some("Stopped by the delegating agent.".into()),
            );
            send_status(host, id, &reply);
        }
        DelegationRequest::Wait {
            run_ids,
            mode,
            timeout_seconds,
        } => {
            let timeout = Duration::from_secs(timeout_seconds);
            let titles = running_titles(host);
            let now = host.now();
            let wait = host
                .book_mut()
                .wait(run_ids, mode, timeout, reply, now, &|run| {
                    titles_of(&titles, run)
                });
            if let Some(wait) = wait {
                host.set_timer(Timer::Wait(wait), timeout);
            }
        }
        DelegationRequest::Continue {
            run_id,
            message,
            background,
        } => follow_up(host, run_id, &message, background, settings, reply)?,
    }
    Ok(())
}

fn send_status<H: DelegationHost>(host: &H, id: u64, reply: &Reply) {
    if let Some(book) = host.book() {
        let status = book.status(id, host.now(), &|run| run_titles(host, run));
        let _ = reply.try_send(Ok(status));
    }
}

fn follow_up<H: DelegationHost>(
    host: &mut H,
    id: u64,
    message: &str,
    background: bool,
    settings: &AgentDelegationSettings,
    reply: Reply,
) -> Result<(), String> {
    let mut run = next_turn(host, id, background, settings)?;
    host.clear_timer(Timer::Session(id));
    let book = host.book_mut();
    book.release(id);
    run.run_id = book.next_run_id();
    if !host.send_prompt(&run.project, run.child, message) {
        host.discard(run.child);
        return Err(ENDED.into());
    }
    if let Some(link) = host
        .session_mut(&run.project, run.child)
        .and_then(|child| child.delegation_mut().child.as_mut())
    {
        link.run_id = run.run_id;
    }
    if let Some(parent) = host.chat_mut(&run.project, &run.parent_chat_id) {
        resume_launch(parent.messages_mut(), &run.launch_call_id, message);
    }
    record_run(host, run, reply);
    Ok(())
}

/// The run a follow-up to run `id` would be (still without an id), or why there can be none.
fn next_turn<H: DelegationHost>(
    host: &H,
    id: u64,
    background: bool,
    settings: &AgentDelegationSettings,
) -> Result<RunEntry, String> {
    let book = host.book().ok_or(ENDED)?;
    if !book.can_start(settings.max_parallel) {
        return Err("Parallel subagent limit reached. Wait for a task to finish.".into());
    }
    let prior = book
        .history
        .finished
        .get(&id)
        .filter(|run| run.can_continue(host.now()))
        .ok_or(ENDED)?;
    let old = &prior.entry;
    let target = targets(host, settings)
        .into_iter()
        .find(|target| same_account(&old.target, target))
        .ok_or("The previous target is no longer available.")?;
    if let Some(role) = &old.role
        && (!target.roles.contains(role) || (!old.read_only && settings.role(role).read_only))
    {
        return Err("The role changed. Start a new task with delegate_task.".into());
    }
    let child = host
        .session(&old.project, old.child)
        .filter(|child| child.is_connected() && !child.run_state().is_busy())
        .ok_or(ENDED)?;
    let parent = host.chat(&old.project, &old.parent_chat_id).ok_or(ENDED)?;
    if child.cwd() != parent.cwd()
        || child.full_auto() && !parent.full_auto()
        || !parent.messages().iter().any(|message| {
            message
                .tool_calls
                .iter()
                .any(|call| call.call_id == old.launch_call_id)
        })
    {
        return Err(ENDED.into());
    }
    let usage = child.usage();
    Ok(RunEntry {
        run_id: 0,
        child: old.child,
        project: old.project.clone(),
        parent_chat_id: old.parent_chat_id.clone(),
        launch_call_id: old.launch_call_id.clone(),
        target,
        reply: None,
        started: host.now(),
        limit: Duration::from_secs(settings.timeout_secs()),
        read_only: old.read_only,
        role: old.role.clone(),
        background,
        first_message: child.messages().len(),
        initial_tokens: usage.total_tokens(),
        initial_cost: usage.cost.as_ref().map_or(0.0, |cost| cost.amount),
        fallback: RunFallback::default(),
    })
}

/// Closes the sessions chat `chat` keeps open for follow-ups.
pub fn release_chat_children<H: DelegationHost>(host: &mut H, project: &Path, chat: &str) {
    let Some(book) = host.book() else {
        return;
    };
    for id in book.finished_of_chat(project, chat) {
        release_session(host, id);
    }
}

/// Forgets the finished runs of a project that is being closed with its sessions.
pub fn forget_project<H: DelegationHost>(host: &mut H, project: &Path) {
    if host.book().is_none() {
        return;
    }
    for (id, _) in host.book_mut().remove_closed(project, |_| false) {
        host.clear_timer(Timer::Session(id));
    }
}

/// Closes a subagent that starts working again after its run ended. Returns whether `event`
/// came from one, and is to be dropped.
pub fn close_stray_child<H: DelegationHost>(
    host: &mut H,
    project: &Path,
    child: LocalSessionId,
    event: &AgentEvent,
) -> bool {
    if !matches!(
        event,
        AgentEvent::AutonomousTurnStarted { .. }
            | AgentEvent::PermissionRequested { .. }
            | AgentEvent::ToolCallUpdated { .. }
            | AgentEvent::WakeupChanged { .. }
            | AgentEvent::BackgroundTaskUpdated { .. }
    ) {
        return false;
    }
    let Some(book) = host.book() else {
        return false;
    };
    let Some(link) = host
        .session(project, child)
        .and_then(|session| session.delegation().child.as_ref())
    else {
        return false;
    };
    if book.run_of_child(child).is_some() {
        return false;
    }
    let run_id = link.run_id;
    release_session(host, run_id);
    true
}

/// Closes the session of finished run `id`, when it is still open for follow-ups.
pub(super) fn release_session<H: DelegationHost>(host: &mut H, id: u64) {
    if host.book().is_none() {
        return;
    }
    if let Some(child) = host.book_mut().release(id) {
        host.clear_timer(Timer::Session(id));
        host.discard(child);
    }
}

/// Tells chat `chat` about finished background runs, at the latest once it is idle.
pub(super) fn queue_wake<H: DelegationHost>(
    host: &mut H,
    project: &Path,
    chat: &str,
    message: String,
) {
    let Some(parent) = host.chat_mut(project, chat) else {
        return;
    };
    let wake = &mut parent.delegation_mut().wake;
    if let Some(pending) = wake {
        pending.push('\n');
        pending.push_str(&message);
    } else {
        *wake = Some(message);
    }
    let local_id = parent.local_id();
    dispatch_wake(host, project, local_id);
}

/// Sends chat session `local_id` its waiting message about finished runs, when it is idle.
pub fn dispatch_wake<H: DelegationHost>(host: &mut H, project: &Path, local_id: LocalSessionId) {
    if host.book().is_none() {
        return;
    }
    let Some(parent) = host.session(project, local_id) else {
        return;
    };
    if parent.delegation().wake.is_none()
        || parent.run_state().is_busy()
        || !parent.is_connected()
        || parent.has_pending_plan()
        || !parent.is_free_for_prompt()
    {
        return;
    }
    let enabled = parent.delegation().enabled
        && host
            .settings()
            .is_some_and(|settings| settings.is_active() && settings.wake_on_finish);
    let message = host
        .session_mut(project, local_id)
        .and_then(|parent| parent.delegation_mut().wake.take());
    if let Some(message) = message
        && enabled
    {
        host.send_wake(project, local_id, &message);
    }
}
