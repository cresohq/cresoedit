//! Message actions for restoring a Codex conversation and its attributable file edits.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::PathBuf;

use creso_agents::{
    ChatMessage, ChatMessageRole, ContextAttachment, LocalSessionId, ProviderId, RewindConflict,
    RewindPlan, RewindResult,
};
use creso_core::{CoreError, Document, DocumentId};
use gpui_kit::component::input::TextareaState;
use gpui_kit::{
    AppContext, AsyncWindowContext, Context, Entity, Focusable, PromptLevel, WeakEntity, Window,
};

use super::AgentSessionUi;
use super::inline_attachments::{
    build_input_content_from_attachments, extract_prompt_with_inline_attachments,
};
use crate::workspace::CresoWorkspace;

pub(super) struct RewindEdit {
    pub(super) id: u64,
    pub(super) input: Entity<TextareaState>,
    pub(super) inline_attachments: HashMap<String, ContextAttachment>,
    header_attachments: Vec<ContextAttachment>,
}

impl AgentSessionUi {
    pub(super) fn can_rewind(&self, message: &ChatMessage) -> bool {
        self.state.provider == ProviderId::Codex
            && message.role == ChatMessageRole::User
            && self
                .state
                .remote_session_id
                .as_deref()
                .is_some_and(|thread| {
                    message
                        .checkpoint
                        .as_ref()
                        .is_some_and(|checkpoint| checkpoint.belongs_to(thread))
                })
    }
}

impl CresoWorkspace {
    pub(super) fn edit_sent_prompt(
        &mut self,
        local_id: LocalSessionId,
        msg_id: u64,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some((index, text, chips)) = self.agents.session(local_id).and_then(|session| {
            if session.rewinding
                || session.state.run_state.is_busy()
                || session.rewind_edit.is_some()
            {
                return None;
            }
            session
                .state
                .messages
                .iter()
                .enumerate()
                .find(|(_, msg)| msg.id == msg_id && session.can_rewind(msg))
                .map(|(index, msg)| (index, msg.text.clone(), msg.context_chips.clone()))
        }) else {
            return;
        };
        let (content, inline_attachments, header_attachments) =
            build_input_content_from_attachments(
                &text,
                &chips,
                &mut self.agents.inline_attachment_seq,
            );
        let input = cx.new(|cx| TextareaState::new(window, cx).auto_grow(2, 8));
        input.update(cx, |state, cx| {
            state.set_value(content, window, cx);
            state.focus(window, cx);
        });
        if let Some(session) = self.agents.session_mut(local_id) {
            session
                .timeline
                .set_edit_focus(index, Some(input.focus_handle(cx)));
            session.rewind_edit = Some(RewindEdit {
                id: msg_id,
                input,
                inline_attachments,
                header_attachments,
            });
        }
        cx.notify();
    }

    pub(super) fn cancel_sent_prompt_edit(
        &mut self,
        local_id: LocalSessionId,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if let Some(session) = self.agents.session_mut(local_id)
            && !session.rewinding
        {
            if let Some(edit) = session.rewind_edit.take()
                && let Some(index) = session
                    .state
                    .messages
                    .iter()
                    .position(|msg| msg.id == edit.id)
            {
                session.timeline.set_edit_focus(index, None);
            }
            self.focus_agent_prompt_input(window, cx);
            cx.notify();
        }
    }

    pub(super) fn rewind_agent_prompt(
        &mut self,
        local_id: LocalSessionId,
        msg_id: u64,
        edit: bool,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) {
        let local_id = self.ensure_agent_session_connected(local_id, cx);
        let Some(session) = self.agents.session_mut(local_id) else {
            return;
        };
        if session.rewinding || session.state.run_state.is_busy() || !session.state.hub_connected {
            if session.state.hub_connected && session.state.run_state.is_busy() {
                self.set_info("Wait for this chat to be ready, then try again.");
                cx.notify();
            }
            return;
        }
        let Some(start) = session
            .state
            .messages
            .iter()
            .position(|msg| msg.id == msg_id && session.can_rewind(msg))
        else {
            return;
        };
        let Some(mut prompt) = session
            .state
            .messages
            .get(start)
            .map(|message| (**message).clone())
        else {
            return;
        };
        if edit {
            let Some(edit) = session
                .rewind_edit
                .as_ref()
                .filter(|edit| edit.id == msg_id)
            else {
                return;
            };
            let content = edit.input.read(cx).content();
            let (text, attachments) = extract_prompt_with_inline_attachments(
                &content,
                &edit.inline_attachments,
                &edit.header_attachments,
            );
            prompt.text = text;
            prompt.context_chips = attachments;
            if prompt.text.is_empty() && prompt.context_chips.is_empty() {
                self.set_error("Enter a prompt or keep an attachment before sending.");
                cx.notify();
                return;
            }
        }
        let Some(checkpoints) = session
            .state
            .messages
            .iter()
            .skip(start)
            .filter(|msg| msg.role == ChatMessageRole::User)
            .map(|msg| msg.checkpoint.clone())
            .collect::<Option<Vec<_>>>()
        else {
            self.set_error("A later message is missing its Codex checkpoint.");
            cx.notify();
            return;
        };
        session.rewinding = true;
        let cwd = session.state.cwd.clone();
        let protected = self.rewind_protected_paths();
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let executor = cx.background_executor().clone();
            let preview = executor
                .spawn(async move { RewindPlan::preview(&cwd, &checkpoints, &protected) })
                .await;
            let outcome = match preview {
                Ok(plan) => confirm_and_rewind(&this, cx, local_id, plan, edit).await,
                Err(err) => Err(err.to_string()),
            };
            let reloaded = match &outcome {
                Ok(Some(result)) => {
                    load_restored_documents(&this, cx, result.restored.clone()).await
                }
                _ => Vec::new(),
            };
            let _ = this.update_in(cx, |ws, window, cx| {
                for (id, path, result) in reloaded {
                    ws.reload_worktree_document(id, &path, result, window, cx);
                }
                ws.finish_rewind(local_id, prompt, edit, outcome, window, cx);
            });
        })
        .detach();
    }

    fn finish_rewind(
        &mut self,
        local_id: LocalSessionId,
        prompt: ChatMessage,
        edit: bool,
        outcome: Result<Option<RewindResult>, String>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(session) = self.agents.session_mut(local_id) else {
            return;
        };
        session.rewinding = false;
        cx.notify();
        let result = match outcome {
            Ok(Some(result)) => result,
            Ok(None) => return,
            Err(err) => {
                self.set_error(format!("Could not rewind this chat. {err}"));
                return;
            }
        };
        session.state.messages.retain(|msg| msg.id < prompt.id);
        session
            .timeline
            .sync_message_count(session.state.messages.len());
        session.rewind_edit = None;
        session.state.last_error = None;
        session.pin_timeline_to_bottom();
        let stored = session.state.to_stored_chat(false);
        self.agents.chat_store.upsert(stored);
        self.persist_workspace_chat_store_async(cx);
        if !result.restored.is_empty() {
            self.refresh_git_async(window, cx);
            self.refresh_active_project(window, cx);
        }
        if result.late_conflicts.is_empty() {
            self.set_info(format!(
                "Chat rewound. Restored {} file(s), skipped {}.",
                result.restored.len(),
                result.skipped,
            ));
            if edit && self.dispatch_agent_prompt(local_id, &prompt.text, &prompt.context_chips, cx)
            {
                return;
            }
        } else {
            self.set_error(
                "Chat rewound with new file conflicts. Review the skipped files before sending.",
            );
            let notice = window.prompt(
                PromptLevel::Warning,
                "Some files changed during rewind",
                Some(&describe_conflicts(&result.late_conflicts)),
                &["OK"],
                cx,
            );
            cx.spawn(async move |_, _| {
                let _ = notice.await;
            })
            .detach();
        }
        let can_restore_into_composer = self.agents.active_session == Some(local_id)
            && self.agents.prompt_input.read(cx).value().is_empty()
            && self.agents.session(local_id).is_some_and(|session| {
                session.state.attachments.is_empty()
                    && session.state.pending_image_pastes.is_empty()
            });
        if can_restore_into_composer {
            let (content, inline_attachments, header_attachments) =
                build_input_content_from_attachments(
                    &prompt.text,
                    &prompt.context_chips,
                    &mut self.agents.inline_attachment_seq,
                );
            if let Some(session) = self.agents.session_mut(local_id) {
                session.state.attachments = header_attachments;
            }
            self.agents.inline_attachments = inline_attachments;
            self.agents
                .prompt_input
                .update(cx, |input, cx| input.set_value(content, window, cx));
            self.focus_agent_prompt_input(window, cx);
        } else if edit && let Some(session) = self.agents.session_mut(local_id) {
            session.state.push_message(
                ChatMessageRole::System,
                format!("Unsent replacement prompt\n\n{}", prompt.text),
                prompt.context_chips,
                false,
            );
            self.persist_live_session(local_id, cx);
        }
    }
}

fn confirm_rewind(
    plan: &RewindPlan,
    edit: bool,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) -> impl Future<Output = bool> + use<> {
    let mut detail = format!(
        "This removes the selected prompt and later messages from this chat. {} file(s) can be restored.",
        plan.file_count(),
    );
    if plan.has_untracked_tools() {
        detail.push_str("\n\nShell commands and other tools may have made changes outside the recorded file edits.");
    }
    if !plan.conflicts().is_empty() {
        detail.push_str("\n\nFiles to leave as they are:\n");
        detail.push_str(&describe_conflicts(plan.conflicts()));
    }
    let action = rewind_action(plan.file_count(), !plan.conflicts().is_empty(), edit);
    let answer = window.prompt(
        PromptLevel::Warning,
        "Rewind to before this message?",
        Some(&detail),
        &["Cancel", action],
        cx,
    );
    async move { matches!(answer.await, Ok(1)) }
}

const fn rewind_action(restored: usize, conflicts: bool, edit: bool) -> &'static str {
    match (conflicts, restored, edit) {
        (false, _, false) => "Rewind",
        (false, _, true) => "Rewind and Send",
        (true, 0, false) => "Rewind Chat Only",
        (true, 0, true) => "Rewind Chat and Send",
        (true, _, false) => "Restore Other Files",
        (true, _, true) => "Restore Other Files and Send",
    }
}

fn describe_conflicts(conflicts: &[RewindConflict]) -> String {
    let mut list = String::new();
    for conflict in conflicts {
        let _ = writeln!(list, "{} — {}", conflict.path.display(), conflict.reason);
    }
    list
}

#[expect(
    clippy::future_not_send,
    reason = "The future borrows GPUI's non-Send AsyncWindowContext across prompt and rewind replies on the window thread"
)]
async fn confirm_and_rewind(
    this: &WeakEntity<CresoWorkspace>,
    cx: &mut AsyncWindowContext,
    local_id: LocalSessionId,
    mut plan: RewindPlan,
    edit: bool,
) -> Result<Option<RewindResult>, String> {
    let executor = cx.background_executor().clone();
    loop {
        let Ok(answer) =
            this.update_in(cx, |_, window, cx| confirm_rewind(&plan, edit, window, cx))
        else {
            return Ok(None);
        };
        if !answer.await {
            return Ok(None);
        }
        let Ok(Some(protected)) = this.update_in(cx, |ws, _, _| {
            ws.agents
                .session(local_id)
                .filter(|session| session.rewinding)
                .map(|_| ws.rewind_protected_paths())
        }) else {
            return Ok(None);
        };
        let (rechecked, changed, protected) = executor
            .spawn(async move {
                let before = plan.file_count();
                plan.recheck(&protected);
                let changed = plan.file_count() != before;
                (plan, changed, protected)
            })
            .await;
        plan = rechecked;
        if changed {
            continue;
        }
        let Ok(request) = this.update_in(cx, |ws, _, _| ws.agents.hub.rewind(local_id, plan))
        else {
            return Ok(None);
        };
        let reply = request.map_err(|err| err.to_string())?;
        let confirmed = reply
            .recv()
            .await
            .map_err(|_| String::from("Codex disconnected while rewinding the chat."))?
            .map_err(|err| err.to_string())?;
        let protected = this
            .update_in(cx, |ws, _, _| ws.rewind_protected_paths())
            .unwrap_or(protected);
        return Ok(Some(
            executor
                .spawn(async move { confirmed.apply(&protected) })
                .await,
        ));
    }
}

type ReloadedDocument = (DocumentId, PathBuf, Result<Document, CoreError>);

fn load_restored_documents(
    this: &WeakEntity<CresoWorkspace>,
    cx: &mut AsyncWindowContext,
    restored: Vec<PathBuf>,
) -> impl Future<Output = Vec<ReloadedDocument>> + use<> {
    let docs = this
        .update_in(cx, |ws, _, _| {
            ws.tabs
                .documents()
                .iter()
                .filter_map(|doc| Some((doc.id(), doc.path()?.to_path_buf())))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    cx.background_executor().spawn(async move {
        docs.into_iter()
            .filter(|(_, path)| {
                restored.contains(path)
                    || path
                        .canonicalize()
                        .is_ok_and(|path| restored.contains(&path))
            })
            .map(|(id, path)| (id, path.clone(), Document::from_file(id, path)))
            .collect()
    })
}

#[cfg(test)]
mod tests {
    use super::rewind_action;

    #[test]
    fn partial_restore_and_chat_only_actions_require_explicit_confirmation() {
        assert_eq!(rewind_action(2, true, false), "Restore Other Files");
        assert_eq!(rewind_action(2, true, true), "Restore Other Files and Send");
        assert_eq!(rewind_action(0, true, false), "Rewind Chat Only");
        assert_eq!(rewind_action(0, true, true), "Rewind Chat and Send");
        assert_eq!(rewind_action(2, false, true), "Rewind and Send");
    }
}
