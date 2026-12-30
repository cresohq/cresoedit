//! Sending a message: into the chat, onto the disk, and only then to the agent.
//!
//! So a message the user saw as sent is never lost, and after a crash the chat says which message
//! may not have arrived instead of sending it twice.

use std::path::Path;

use creso_agents::creso_mcp::delegation::DelegationNote;
use creso_agents::delegation as runs;
use creso_agents::{
    AgentEvent, AgentRunState, ChatMessageRole, ContextAttachment, HandoffFileChange,
    LocalSessionId, format_history_handoff,
};
use creso_chats_client::store::StoreError;

use crate::agent_panel::state::AgentSessionState;
use crate::agent_panel::state::alone::Asks;
use crate::agent_panel::state::sending::{Delivery, Outgoing};
use crate::agent_registry::delegation::RunHost;
use crate::agent_registry::runtime::normalize_workspace_path;
use crate::agent_registry::{AgentRegistry, Used};
use crate::context::Cx;
use crate::phone::Phone;
use crate::words::ChatError;

impl AgentRegistry {
    /// Adds a prompt to the chat and sends it once the chat is saved, telling a handoff which files
    /// the chat changed. Returns `false` when the chat cannot take it.
    pub(in crate::agent_registry) fn dispatch_prompt_with_files(
        cwd: &Path,
        local_id: LocalSessionId,
        prompt: &str,
        attachments: &[ContextAttachment],
        changed_files: &[HandoffFileChange],
        author: ChatMessageRole,
        cx: &mut Cx<'_>,
    ) -> bool {
        if !cx.has_global::<Self>() {
            return false;
        }
        let canonical_cwd = normalize_workspace_path(cwd);
        let note = runs::next_note(&RunHost(cx), &canonical_cwd, local_id);
        let now = cx.now();
        let spoken = Phone::call_note(&canonical_cwd, local_id, cx);
        let started = Self::with_session_mut(&canonical_cwd, local_id, cx, |s| {
            if author == ChatMessageRole::System {
                s.next_asks = Asks::AsBefore;
            }
            s.begin_asking();
            if let Some(Err(error)) = s.target_folder() {
                s.last_error = Some(error);
                return None;
            }
            if s.supports_images == Some(false) && attachments.iter().any(|a| a.image.is_some()) {
                s.last_error = Some(ChatError::ImagesUnsupported);
                return None;
            }
            // Only the wire prompt includes history. Keep the local message and its chips intact.
            let mut wire_attachments = attachments.to_vec();
            let wire_prompt = if s.needs_history_handoff {
                format_history_handoff(
                    s.messages.iter().map(AsRef::as_ref),
                    prompt,
                    changed_files,
                    &mut wire_attachments,
                )
            } else {
                prompt.to_owned()
            };
            let wire_prompt = s.background.prompt_with_cancelled_note(wire_prompt);
            let (wire_prompt, setup_result) = s.setup.wire(wire_prompt);
            let noted = note.as_ref().and_then(|note| {
                runs::wire_with_note(prompt, &wire_prompt, note)
                    .map(|wire| (wire, matches!(note, DelegationNote::Guidance(_))))
            });
            let (wire_prompt, guidance) = noted.unwrap_or((wire_prompt, false));
            let wire_prompt = runs::wire_with_context(prompt, wire_prompt, spoken.as_deref());
            if let Some(target) = &s.target {
                target.map_attachments(&canonical_cwd, &mut wire_attachments);
            }
            let cleared_usage_limit = s.usage_limit_continue.take().is_some();
            let message = s
                .push_message(author, prompt.to_owned(), attachments.to_vec(), false)
                .id;
            s.clear_prompt_suggestion();
            s.run_state = AgentRunState::Working;
            s.turn_started_at = Some(now);
            s.last_turn_duration = None;
            s.text_needs_break = false;
            s.last_error = None;
            s.delivery = Delivery::Saving(Outgoing {
                message,
                wire: (wire_prompt, wire_attachments),
                guidance,
                setup_result,
            });
            // Nobody sees a hidden session, and it is not saved.
            let chat_id = (!s.ephemeral).then(|| s.chat_id.clone());
            Some((message, chat_id, cleared_usage_limit))
        });
        let Some((message, chat_id, cleared_usage_limit)) = started.flatten() else {
            return false;
        };
        if cleared_usage_limit {
            Self::reschedule_usage_limit_timer(cx);
        }
        let Some(chat_id) = chat_id else {
            return Self::send_outgoing(&canonical_cwd, local_id, message, cx).is_ok();
        };
        let saved = cx.update_global::<Self, _>(|reg, cx| {
            // Also while the other chats are still being loaded: they are saved one by one.
            let runtime = reg.workspaces.get_mut(&canonical_cwd)?;
            let (chat, settled) = runtime.take_save(local_id, Used::Now)?;
            let writer = &mut reg.persistence;
            Some(writer.save_before_sending(&canonical_cwd, chat, settled, message, cx))
        });
        cx.tell_show_end(&canonical_cwd, &chat_id);
        cx.spawn(async move |cx| {
            let result = match saved {
                Some(saved) => saved
                    .recv()
                    .await
                    .unwrap_or_else(|_| Err(StoreError::Other(String::from("saving ended early")))),
                None => Err(StoreError::Other(String::from("the chat is not saved"))),
            };
            cx.update(|cx| Self::finish_sending(&canonical_cwd, &chat_id, message, result, cx));
        })
        .detach();
        true
    }

    /// Sends the message `message` of `chat_id`, or takes it back when it is not saved.
    fn finish_sending(
        canonical_cwd: &Path,
        chat_id: &str,
        message: u64,
        saved: Result<(), StoreError>,
        cx: &mut Cx<'_>,
    ) {
        let session = cx
            .try_global::<Self>()
            .and_then(|reg| reg.workspaces.get(canonical_cwd))
            .and_then(|runtime| runtime.session_by_chat_id(chat_id))
            .map(|session| session.local_id);
        // It was closed meanwhile. Archiving noted that the message was given up.
        let Some(local_id) = session else {
            return;
        };
        let sent = match saved {
            Ok(()) => Self::send_outgoing(canonical_cwd, local_id, message, cx),
            Err(error) => {
                let waits = Self::with_session_mut(canonical_cwd, local_id, cx, |s| {
                    s.take_outgoing(message).is_some()
                });
                if waits != Some(true) {
                    return;
                }
                Err(ChatError::NotSaved(error))
            }
        };
        let Err(error) = sent else {
            return;
        };
        Self::with_session_mut(canonical_cwd, local_id, cx, |s| {
            s.take_back(message);
            s.run_state = AgentRunState::Error;
            s.turn_started_at = None;
            s.last_error = Some(error.clone());
        });
        Self::persist_live_session(canonical_cwd, local_id, cx);
        Self::handle_session_error(canonical_cwd, local_id, error, cx);
    }

    /// Hands the message `message` to the agent, unless it was given up.
    fn send_outgoing(
        canonical_cwd: &Path,
        local_id: LocalSessionId,
        message: u64,
        cx: &mut Cx<'_>,
    ) -> Result<(), ChatError> {
        cx.update_global::<Self, _>(|reg, _| {
            let session = reg
                .workspaces
                .get_mut(canonical_cwd)
                .and_then(|runtime| runtime.session_mut(local_id));
            let Some((s, outgoing)) = session.and_then(|s| {
                let outgoing = s.take_outgoing(message)?;
                Some((s, outgoing))
            }) else {
                return Ok(());
            };
            let (prompt, attachments) = outgoing.wire;
            if let Err(error) = reg.hub.send_prompt(local_id, prompt, attachments) {
                let error = ChatError::from(error);
                if s.ephemeral {
                    // The caller still has it.
                    s.messages.retain(|other| other.id != message);
                    s.run_state = AgentRunState::Error;
                    s.turn_started_at = None;
                    s.last_error = Some(error.clone());
                }
                return Err(error);
            }
            s.delegation.guidance_sent |= outgoing.guidance;
            s.needs_history_handoff = false;
            s.background.forget_cancelled_note();
            if let Some(heard) = &outgoing.setup_result {
                s.setup.told(heard);
            }
            s.delivery = Delivery::Sent(message);
            Ok(())
        })
    }

    /// Stops a turn whose message was not sent yet. Returns whether there was one.
    pub(in crate::agent_registry) fn stop_before_sending(
        canonical_cwd: &Path,
        local_id: LocalSessionId,
        cx: &mut Cx<'_>,
    ) -> bool {
        let gave_up = Self::with_session_mut(
            canonical_cwd,
            local_id,
            cx,
            AgentSessionState::give_up_sending,
        );
        if gave_up != Some(true) {
            return false;
        }
        // For everybody who waits for the turn it ended like any other.
        let ended = AgentEvent::TurnCompleted {
            local_id,
            stop_reason: Some(String::from("cancelled")),
        };
        Self::apply_agent_event_batch(vec![ended], cx);
        true
    }

    /// Saves which messages the agent has, unless that is saved already.
    pub(in crate::agent_registry) fn save_settled(
        canonical_cwd: &Path,
        local_id: LocalSessionId,
        cx: &mut Cx<'_>,
    ) {
        let registry = cx.global::<Self>();
        let session = registry.workspaces.get(canonical_cwd);
        let session = session.and_then(|runtime| runtime.session(local_id));
        if session.is_some_and(|session| !session.ephemeral && session.has_settled()) {
            Self::persist_live_session(canonical_cwd, local_id, cx);
        }
    }

    /// Lets the paused messages of a chat be sent.
    pub fn resume_queue(canonical_cwd: &Path, local_id: LocalSessionId, cx: &mut Cx<'_>) {
        cx.update_global::<Self, _>(|reg, cx| {
            let runtime = reg.workspaces.get_mut(canonical_cwd);
            let Some(session) = runtime.and_then(|runtime| runtime.session_mut(local_id)) else {
                return;
            };
            if session.queue_paused {
                session.queue_paused = false;
                reg.persistence
                    .resume_queue(canonical_cwd, &session.chat_id, cx);
            }
        });
        Self::ensure_timer_running(cx);
        Self::start_prompt_queue(canonical_cwd, local_id, cx);
    }

    /// Carries out what the user decided about a message nobody knows to have arrived.
    pub fn settle_sent(
        canonical_cwd: &Path,
        local_id: LocalSessionId,
        message: u64,
        again: bool,
        cx: &mut Cx<'_>,
    ) {
        let prompt = Self::with_session_mut(canonical_cwd, local_id, cx, |s| {
            let prompt = s.settle_sent(message, again)?;
            Some(
                s.prompt_queue
                    .enqueue_front(prompt.text, prompt.attachments),
            )
        });
        Self::persist_live_session(canonical_cwd, local_id, cx);
        if let Some(prompt) = prompt.flatten() {
            // Also when the others are paused or wait for a turn.
            Self::with_session_mut(canonical_cwd, local_id, cx, |s| s.send_now = Some(prompt));
            Self::start_prompt_queue(canonical_cwd, local_id, cx);
        }
    }
}
