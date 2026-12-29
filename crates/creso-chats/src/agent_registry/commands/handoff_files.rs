//! Sending a history handoff together with the files the chat already changed.
//!
//! The list comes from the local history, which reads from disk, so it is collected on the
//! background executor once per handoff. Meanwhile the handoff prompt waits at the front of the
//! chat's prompt queue (shown and saved like any queued prompt) and later prompts queue behind
//! it. Once the list is ready, the queue sends the prompt with it.

use std::mem;
use std::path::Path;

use crate::context::{Cx, ReadCx};
use creso_agents::{ContextAttachment, LocalSessionId};
use creso_history::ChatFileChange;

use super::super::AgentRegistry;
use super::super::runtime::normalize_workspace_path;
use crate::agent_panel::AgentSessionState;
use crate::agent_panel::state::alone::Asks;
use crate::agent_panel::state::handoff_files::{HandoffFiles, handoff_file_changes};

/// What to do with a prompt before it is dispatched.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HandoffStep {
    /// Send it now; any collected list goes with it.
    SendNow,
    /// Queue it and start collecting the list.
    Collect,
    /// A list is being collected for an earlier prompt: queue this one behind it.
    Queue,
}

/// Decides how a prompt to `session` goes out. Prompts that fail the dispatch checks right away
/// (unavailable target, unsupported images) are sent now so the error shows without delay.
fn handoff_step(
    session: &AgentSessionState,
    attachments: &[ContextAttachment],
    enabled: bool,
) -> HandoffStep {
    if !enabled || !session.needs_history_handoff || session.ephemeral {
        return HandoffStep::SendNow;
    }
    match session.handoff_files {
        HandoffFiles::Ready(_) => return HandoffStep::SendNow,
        HandoffFiles::Collecting => return HandoffStep::Queue,
        HandoffFiles::NotCollected => {}
    }
    let target_unavailable = session
        .target
        .as_ref()
        .is_some_and(|target| target.location().is_err());
    let images_refused =
        session.supports_images == Some(false) && attachments.iter().any(|a| a.image.is_some());
    if target_unavailable || images_refused {
        HandoffStep::SendNow
    } else {
        HandoffStep::Collect
    }
}

/// Whether the changed-files list is wanted: the setting is on and Local History records.
fn enabled(cx: &ReadCx<'_>) -> bool {
    crate::history::is_on(cx) && cx.settings().is_none_or(|settings| settings.handoff_files)
}

impl AgentRegistry {
    /// Dispatches a prompt immediately on a connected live session. A history handoff first
    /// collects the files the chat already changed in the background, then sends.
    pub fn dispatch_prompt_now(
        cwd: &Path,
        local_id: LocalSessionId,
        prompt: &str,
        attachments: &[ContextAttachment],
        cx: &mut Cx<'_>,
    ) -> bool {
        if !cx.has_global::<Self>() {
            return false;
        }
        let enabled = enabled(cx);
        let canonical_cwd = normalize_workspace_path(cwd);
        let step = cx.update_global::<Self, _>(|reg, _| {
            let s = reg
                .workspaces
                .get_mut(&canonical_cwd)
                .and_then(|rt| rt.session_mut(local_id))?;
            let step = handoff_step(s, attachments, enabled);
            match step {
                HandoffStep::SendNow => {}
                HandoffStep::Collect => {
                    let unasked = std::mem::take(&mut s.next_asks) == Asks::No;
                    let id = s
                        .prompt_queue
                        .enqueue_front(prompt.to_owned(), attachments.to_vec());
                    s.mark_unasked(id, unasked);
                    if s.full_auto && s.automatic_prompt.is_none() {
                        s.automatic_prompt = Some(id);
                    }
                }
                HandoffStep::Queue => {
                    let unasked = std::mem::take(&mut s.next_asks) == Asks::No;
                    let id = s
                        .prompt_queue
                        .enqueue(prompt.to_owned(), attachments.to_vec());
                    s.mark_unasked(id, unasked);
                }
            }
            Some(step)
        });
        match step {
            None | Some(HandoffStep::SendNow) => {}
            Some(HandoffStep::Collect) => {
                Self::start_handoff_files(&canonical_cwd, local_id, attachments, cx);
                Self::persist_live_session(&canonical_cwd, local_id, cx);
                return true;
            }
            Some(HandoffStep::Queue) => {
                Self::persist_live_session(&canonical_cwd, local_id, cx);
                return true;
            }
        }
        let files = Self::with_session_mut(&canonical_cwd, local_id, cx, |s| {
            match &mut s.handoff_files {
                HandoffFiles::Ready(files) => {
                    let files = mem::take(files);
                    s.handoff_files = HandoffFiles::NotCollected;
                    files
                }
                HandoffFiles::NotCollected | HandoffFiles::Collecting => Vec::new(),
            }
        })
        .unwrap_or_default();
        Self::dispatch_prompt_with_files(
            &canonical_cwd,
            local_id,
            prompt,
            attachments,
            &files,
            creso_agents::ChatMessageRole::User,
            cx,
        )
    }

    /// Starts collecting the changed files of a handoff when the next prompt to `local_id`
    /// needs them. Returns `true` when it started: the queue continues once the list is ready.
    pub(in crate::agent_registry) fn start_handoff_files(
        canonical_cwd: &Path,
        local_id: LocalSessionId,
        attachments: &[ContextAttachment],
        cx: &mut Cx<'_>,
    ) -> bool {
        if !enabled(cx) {
            return false;
        }
        let chat_id = Self::with_session_mut(canonical_cwd, local_id, cx, |s| {
            if handoff_step(s, attachments, true) != HandoffStep::Collect {
                return None;
            }
            s.handoff_files = HandoffFiles::Collecting;
            Some(s.chat_id.clone())
        })
        .flatten();
        let Some(chat_id) = chat_id else {
            return false;
        };
        let task = cx.chat_file_changes(canonical_cwd, &chat_id);
        let project = canonical_cwd.to_path_buf();
        cx.spawn(async move |cx| {
            let changes = task.await;
            cx.update(|cx| Self::finish_handoff_files(&project, &chat_id, changes, cx));
        })
        .detach();
        true
    }

    /// Stores the collected list for `chat_id` and lets its queue send the handoff prompt.
    fn finish_handoff_files(
        canonical_cwd: &Path,
        chat_id: &str,
        changes: Vec<ChatFileChange>,
        cx: &mut Cx<'_>,
    ) {
        if !cx.has_global::<Self>() {
            return;
        }
        let local_id = cx.update_global::<Self, _>(|reg, _| {
            let s = reg
                .workspaces
                .get_mut(canonical_cwd)?
                .sessions
                .iter_mut()
                .find(|s| !s.ephemeral && s.chat_id == chat_id)?;
            if s.handoff_files != HandoffFiles::Collecting {
                return None;
            }
            let messages = s.messages.iter().map(AsRef::as_ref);
            s.handoff_files = HandoffFiles::Ready(handoff_file_changes(changes, chat_id, messages));
            Some(s.local_id)
        });
        if let Some(local_id) = local_id {
            Self::dispatch_next_queued_prompt(canonical_cwd, local_id, cx);
        }
    }
}

#[cfg(test)]
mod tests;
