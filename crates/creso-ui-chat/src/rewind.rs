//! Message actions for restoring a Codex conversation and its attributable file edits.

use creso_chats_client::copy::ChatKey;
use creso_chats_client::protocol::{Answer, ChatAction, RewindTurns, RewoundPrompt};
use creso_chats_client::words::ChatError;
use creso_ui_agents::chats;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use creso_agents::{ChatMessage, ContextAttachment, RewindPlan, RewindPreview, RewindResult};
use creso_core::{CoreError, Document, DocumentId};
use creso_kit::component::input::TextareaState;
use creso_kit::{App, AppContext, AsyncApp, AsyncWindowContext, Entity, Focusable, Window};
use creso_ui_shared::text::describe_conflicts;

use super::SessionViewUi;
use super::file_picker::FileMenuView;
use super::inline_attachments::{
    build_input_content_from_attachments, extract_prompt_with_inline_attachments,
};
use crate::{Chat, ChatContext, ChatHandle};

mod away;

pub(super) struct RewindEdit {
    pub(super) id: u64,
    pub(super) input: Entity<TextareaState>,
    pub(super) inline_attachments: HashMap<String, ContextAttachment>,
    header_attachments: Vec<ContextAttachment>,
    pub(crate) file_menu: Entity<FileMenuView>,
}

impl Chat {
    pub(super) fn edit_sent_prompt(
        &self,
        chat_key: ChatKey,
        msg_id: u64,
        window: &mut Window,
        cx: &mut ChatContext<'_>,
    ) {
        let Some((index, text, chips)) = self.agent_session_ref(chat_key, cx).and_then(|session| {
            if session.state.rewinding
                || session.state.run_state.is_busy()
                || session.ui.rewind_edit.is_some()
            {
                return None;
            }
            session
                .state
                .messages
                .iter()
                .enumerate()
                .find(|(_, msg)| msg.id == msg_id && session.state.can_rewind(msg))
                .map(|(index, msg)| (index, msg.text.clone(), msg.context_chips.clone()))
        }) else {
            return;
        };
        let (content, inline_attachments, header_attachments) =
            self.update_agent_state(cx, |agents| {
                build_input_content_from_attachments(
                    &text,
                    &chips,
                    &mut agents.inline_attachment_seq,
                )
            });
        let input = cx.new(|cx| TextareaState::new(window, cx).auto_grow(2, 8));
        input.update(cx, |state, cx| {
            state.set_value(content, window, cx);
            state.focus(window, cx);
        });
        let focus = input.focus_handle(cx);
        let panel = self.panel().downgrade();
        let workspace = cx.handle();
        let file_menu = cx.new(|cx| FileMenuView::new(&input, panel, workspace, window, cx));
        self.update_agent_ui(chat_key, cx, |ui| {
            ui.timeline.set_edit_focus(index, Some(focus));
            ui.rewind_edit = Some(RewindEdit {
                id: msg_id,
                input,
                inline_attachments,
                header_attachments,
                file_menu,
            });
        });
        cx.notify();
    }

    pub(super) fn cancel_sent_prompt_edit(
        &self,
        chat_key: ChatKey,
        window: &mut Window,
        cx: &mut ChatContext<'_>,
    ) {
        if self
            .agent_session(chat_key, cx)
            .is_none_or(|session| session.rewinding)
        {
            return;
        }
        let edit_id = self
            .update_agent_ui(chat_key, cx, |ui| ui.rewind_edit.take())
            .flatten()
            .map(|edit| edit.id);
        if let Some(edit_id) = edit_id {
            let msg_idx = self
                .agent_session(chat_key, cx)
                .and_then(|s| s.messages.iter().position(|msg| msg.id == edit_id));
            if let Some(index) = msg_idx {
                self.update_agent_ui(chat_key, cx, |ui| ui.timeline.set_edit_focus(index, None));
            }
        }
        self.focus_agent_prompt_input(window, cx);
        cx.notify();
    }

    /// The message `msg_id` as the user changed it.
    fn edited_prompt(
        &self,
        chat_key: ChatKey,
        msg_id: u64,
        cx: &App,
    ) -> Option<(String, Vec<ContextAttachment>)> {
        let session = self.agent_session_ref(chat_key, cx)?;
        let edit = session.ui.rewind_edit.as_ref();
        let edit = edit.filter(|edit| edit.id == msg_id)?;
        let content = edit.input.read(cx).content();
        Some(extract_prompt_with_inline_attachments(
            &content,
            &edit.inline_attachments,
            &edit.header_attachments,
        ))
    }

    pub(super) fn rewind_agent_prompt(
        &mut self,
        chat_key: ChatKey,
        msg_id: u64,
        edit: bool,
        window: &Window,
        cx: &mut ChatContext<'_>,
    ) {
        let Some(session) = self.agent_session(chat_key, cx) else {
            return;
        };
        if !session.hub_connected {
            cx.act(chat_key, ChatAction::Connect, move |this, _, cx| {
                let session = this.agent_session(chat_key, cx);
                if session.is_some_and(|chat| chat.hub_connected && chat.run_state.is_busy()) {
                    this.set_info(tr!("agents.rewind.wait_for_this_chat_to_be"));
                    cx.notify();
                }
            });
            return;
        }
        if session.rewinding || session.run_state.is_busy() {
            if session.run_state.is_busy() {
                self.set_info(tr!("agents.rewind.wait_for_this_chat_to_be"));
                cx.notify();
            }
            return;
        }
        let cwd = session.cwd.clone();
        let Some((first_removed, mut prompt, checkpoints)) =
            self.agent_session(chat_key, cx).and_then(|session| {
                let start = session
                    .messages
                    .iter()
                    .position(|msg| msg.id == msg_id && session.can_rewind(msg))?;
                let prompt = (**session.messages.get(start)?).clone();
                let checkpoints = session
                    .messages
                    .iter()
                    .skip(start)
                    .filter(|msg| msg.is_turn_prompt())
                    .map(|msg| msg.checkpoint.clone())
                    .collect::<Option<Vec<_>>>();
                Some((start, prompt, checkpoints))
            })
        else {
            return;
        };
        if edit {
            let Some((text, attachments)) = self.edited_prompt(chat_key, msg_id, cx) else {
                return;
            };
            prompt.text = text;
            prompt.context_chips = attachments;
            if prompt.text.is_empty() && prompt.context_chips.is_empty() {
                self.set_error(tr!("agents.rewind.enter_a_prompt_or_keep_an"));
                cx.notify();
                return;
            }
        }
        let Some(checkpoints) = checkpoints else {
            self.set_error(tr!("agents.rewind.a_later_message_is_missing_its"));
            cx.notify();
            return;
        };
        if self.is_away(cx) {
            self.rewind_there(chat_key, prompt, first_removed, edit, window, cx);
            return;
        }
        let bound_cwd = self.bound_agent_cwd(cx);
        cx.act_or_say(chat_key, ChatAction::BeginRewind);
        let protected = self.unsaved_paths();
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let executor = cx.background_executor().clone();
            let preview = executor
                .spawn(async move { RewindPlan::preview(&cwd, &checkpoints, &protected) })
                .await;
            let outcome = match preview {
                Ok(plan) => confirm_and_rewind(&this, cx, &bound_cwd, chat_key, plan, edit).await,
                Err(err) => Err(err.to_string()),
            };
            let reloaded = match &outcome {
                Ok(Some(result)) => {
                    load_restored_documents(&this, cx, &bound_cwd, result.restored.clone()).await
                }
                _ => Vec::new(),
            };
            let end = RewindEnd {
                prompt,
                edit,
                outcome,
                first_removed,
            };
            end_rewind(&this, cx, &bound_cwd, chat_key, end, reloaded).await;
        })
        .detach();
    }

    /// True while this window still shows the project at `cwd`.
    fn shows_agent_project(&self, cwd: &Path, cx: &App) -> bool {
        self.bound_agent_cwd(cx) == cwd
    }

    /// Shows the end of a rewind in the window that started it. The chat itself is rewound
    /// already and goes on with the edited prompt if it was `sent`.
    fn finish_rewind(
        &mut self,
        chat_key: ChatKey,
        end: RewindEnd,
        sent: bool,
        window: &mut Window,
        cx: &mut ChatContext<'_>,
    ) {
        cx.notify();
        let RewindEnd {
            prompt,
            edit,
            outcome,
            first_removed: remaining,
        } = end;
        let result = match outcome {
            Ok(Some(result)) => result,
            Ok(None) => return,
            Err(err) => {
                self.set_error(tr!("agents.rewind.could_not_rewind_this_chat", err));
                return;
            }
        };
        self.update_agent_ui(chat_key, cx, |ui| show_rewound_chat(ui, remaining));
        if !result.restored.is_empty() && !self.is_away(cx) {
            self.refresh_project(window, cx);
        }
        if result.late_conflicts.is_empty() {
            self.set_info(rewind_status(&result));
            if sent {
                return;
            }
        } else {
            self.set_error(tr!("agents.rewind.chat_rewound_with_new_file_conflicts"));
            // A notice only: nothing waits for the answer.
            drop(
                creso_ui_shared::confirm_dialog::ConfirmDialog::new(
                    "rewind-late-conflicts",
                    tr!("agents.rewind.some_files_changed_during_rewind"),
                )
                .detail(describe_conflicts(
                    result
                        .late_conflicts
                        .iter()
                        .map(|conflict| (conflict.path.as_path(), &conflict.reason)),
                ))
                .primary(tr!("common.ok"))
                .open(window, cx),
            );
        }
        let can_restore_into_composer = self.active_agent_session_id(cx) == Some(chat_key)
            && self
                .agent_state(cx)
                .prompt_input
                .read(cx)
                .value()
                .is_empty()
            && self.agent_session(chat_key, cx).is_some_and(|session| {
                session.attachments.is_empty() && session.pending_image_pastes.is_empty()
            });
        if can_restore_into_composer {
            let (content, inline_attachments, header_attachments) =
                self.update_agent_state(cx, |agents| {
                    build_input_content_from_attachments(
                        &prompt.text,
                        &prompt.context_chips,
                        &mut agents.inline_attachment_seq,
                    )
                });
            let attachments = header_attachments;
            cx.act_or_say(chat_key, ChatAction::SetAttachments { attachments });
            self.update_agent_state(cx, |agents| agents.inline_attachments = inline_attachments);
            self.agent_state(cx)
                .prompt_input
                .clone()
                .update(cx, |input, cx| input.set_value(content, window, cx));
            self.focus_agent_prompt_input(window, cx);
        } else if edit {
            let action = ChatAction::KeepUnsent {
                text: prompt.text,
                attachments: prompt.context_chips,
            };
            cx.act_or_say(chat_key, action);
        }
    }
}

/// How a rewind ended.
struct RewindEnd {
    /// The prompt the chat was rewound to (with the edited text when `edit`).
    prompt: ChatMessage,
    edit: bool,
    outcome: Result<Option<RewindResult>, String>,
    /// The place of the first message that goes, and so the number of those that stay.
    first_removed: usize,
}

impl RewindEnd {
    /// The edited prompt the chat goes on with. `keep` leaves it in the chat if it is not sent.
    fn next_prompt(&self, keep: bool) -> Option<RewoundPrompt> {
        let result = self.outcome.as_ref().ok()?.as_ref()?;
        self.edit.then(|| RewoundPrompt {
            text: self.prompt.text.clone(),
            attachments: self.prompt.context_chips.clone(),
            send: result.late_conflicts.is_empty(),
            keep,
        })
    }
}

/// Ends a rewind in the project it started in, also when its window closed or switched projects
/// meanwhile: the chat is updated and unlocked first, then the window shows the result if it
/// still shows that project. Without such a window, an edited prompt that cannot be sent stays in
/// the chat.
#[expect(
    clippy::future_not_send,
    reason = "The future borrows GPUI's non-Send AsyncWindowContext on the window thread"
)]
async fn end_rewind(
    this: &ChatHandle,
    cx: &mut AsyncWindowContext,
    cwd: &Path,
    chat_key: ChatKey,
    end: RewindEnd,
    reloaded: Vec<ReloadedDocument>,
) {
    let shown = |cx: &mut AsyncWindowContext| {
        this.update_in(cx, |ws, _, cx| ws.shows_agent_project(cwd, cx))
            .unwrap_or(false)
    };
    let from = matches!(end.outcome, Ok(Some(_))).then_some(end.prompt.id);
    let prompt = end.next_prompt(!shown(cx));
    let remaining = end.first_removed;
    let chat_id = AsyncApp::update(cx, |cx| {
        let (_, chat) = chats::chat(chat_key, cx)?;
        Some(chat.chat_id.clone())
    });
    let finish = ChatAction::FinishRewind { from, prompt };
    let finished = AsyncApp::update(cx, |cx| chats::answer_to(chat_key, finish, cx));
    let sent = matches!(finished.recv().await, Ok(Ok(Answer::Changed(true))));
    if shown(cx) {
        let _ = this.update_in(cx, |ws, window, cx| {
            // Restored files are on disk even when the chat is gone: open tabs must show them.
            for (id, path, result) in reloaded {
                ws.reload_document(id, &path, result, window, cx);
            }
            if chat_id.is_some() {
                ws.finish_rewind(chat_key, end, sent, window, cx);
            }
        });
        return;
    }
    // A window that switched projects keeps its view of the chat for when it switches back.
    if let Some(chat_id) = chat_id.filter(|_| from.is_some()) {
        let _ = this.update_in(cx, |ws, _, cx| {
            ws.update_agent_state(cx, |agents| {
                if let Some(ui) = agents.ui_by_chat.get_mut(&chat_id) {
                    show_rewound_chat(ui, remaining);
                }
            });
        });
    }
}

/// Drops the finished edit and scrolls a rewound chat with `remaining` messages to its end.
fn show_rewound_chat(ui: &mut SessionViewUi, remaining: usize) {
    ui.timeline.sync_message_count(remaining);
    ui.rewind_edit = None;
    ui.pin_timeline_to_bottom();
}

fn confirm_rewind(
    preview: &RewindPreview,
    edit: bool,
    window: &mut Window,
    cx: &mut ChatContext<'_>,
) -> impl Future<Output = bool> + use<> {
    let mut detail = tr!(
        "agents.rewind.this_removes_the_selected_prompt_and",
        file_count = preview.files
    );
    if preview.has_untracked_tools {
        detail.push_str(tr!("agents.rewind.shell_commands_and_other_tools_may"));
    }
    if !preview.conflicts.is_empty() {
        detail.push_str(tr!("agents.rewind.files_to_leave_as_they_are"));
        detail.push_str(&describe_conflicts(
            preview
                .conflicts
                .iter()
                .map(|conflict| (conflict.path.as_path(), &conflict.reason)),
        ));
    }
    let action = rewind_action(preview.files, !preview.conflicts.is_empty(), edit);
    let answer = creso_ui_shared::confirm_dialog::ConfirmDialog::new(
        "rewind-confirm",
        tr!("agents.rewind.rewind_to_before_this_message"),
    )
    .detail(detail)
    .secondary(tr!("common.cancel"))
    .danger(action)
    .open(window, cx);
    async move { answer.await == Some(1) }
}

fn rewind_action(restored: usize, conflicts: bool, edit: bool) -> &'static str {
    match (conflicts, restored, edit) {
        (_, 0, false) => tr!("agents.rewind.rewind_chat_only"),
        (_, 0, true) => tr!("agents.rewind.rewind_chat_and_send"),
        (false, _, false) => tr!("agents.rewind.rewind_and_restore_files"),
        (false, _, true) => tr!("agents.rewind.restore_files_and_send"),
        (true, _, false) => tr!("agents.rewind.restore_other_files"),
        (true, _, true) => tr!("agents.rewind.restore_other_files_and_send"),
    }
}

fn rewind_status(result: &RewindResult) -> String {
    let mut status = tr!(
        "agents.rewind.chat_rewound_restored_file_s_skipped",
        count = result.restored.len(),
        skipped = result.skipped
    );
    if result.has_untracked_tools {
        status.push_str(tr!("agents.rewind.unrecorded_tool_changes_may_still_be"));
    }
    status
}

#[expect(
    clippy::future_not_send,
    reason = "The future borrows GPUI's non-Send AsyncWindowContext across prompt and rewind replies on the window thread"
)]
async fn confirm_and_rewind(
    this: &ChatHandle,
    cx: &mut AsyncWindowContext,
    cwd: &Path,
    chat_key: ChatKey,
    mut plan: RewindPlan,
    edit: bool,
) -> Result<Option<RewindResult>, String> {
    let executor = cx.background_executor().clone();
    loop {
        let preview = plan.summary();
        let Ok(answer) = this.update_in(cx, |_, window, cx| {
            confirm_rewind(&preview, edit, window, cx)
        }) else {
            return Ok(None);
        };
        if !answer.await {
            return Ok(None);
        }
        // Confirming after this window switched projects cancels: its open files belong to the
        // other project now.
        let Ok(Some(protected)) = this.update_in(cx, |ws, _, cx| {
            ws.agent_session(chat_key, cx)
                .filter(|session| session.rewinding && ws.shows_agent_project(cwd, cx))
                .map(|_| ws.unsaved_paths())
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
        let (thread, before, latest) = plan.turns();
        let turns = ChatAction::RewindAgent(RewindTurns {
            thread_id: thread.to_owned(),
            before_turn_id: before.to_owned(),
            latest_turn_id: latest.to_owned(),
        });
        let rewound = AsyncApp::update(cx, |cx| chats::answer_to(chat_key, turns, cx));
        match rewound.recv().await {
            Ok(Ok(_)) => {}
            Ok(Err(ChatError::CliExited)) | Err(_) => {
                return Err(tr!("agents.rewind.codex_disconnected_while_rewinding_the").into());
            }
            Ok(Err(error)) => return Err(error.text()),
        }
        let protected = this
            .update_in(cx, |ws, _, cx| {
                ws.shows_agent_project(cwd, cx).then(|| ws.unsaved_paths())
            })
            .ok()
            .flatten()
            .unwrap_or(protected);
        return Ok(Some(
            executor.spawn(async move { plan.apply(&protected) }).await,
        ));
    }
}

type ReloadedDocument = (DocumentId, PathBuf, Result<Document, CoreError>);

fn load_restored_documents(
    this: &ChatHandle,
    cx: &mut AsyncWindowContext,
    cwd: &Path,
    restored: Vec<PathBuf>,
) -> impl Future<Output = Vec<ReloadedDocument>> + use<> {
    let docs = this
        .update_in(cx, |ws, _, cx| {
            if !ws.shows_agent_project(cwd, cx) {
                return Vec::new();
            }
            ws.documents()
                .iter()
                .filter_map(|doc| Some((doc.id(), doc.path()?.to_path_buf(), doc.reload_spec())))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    cx.background_executor().spawn(
        #[expect(clippy::disallowed_methods, reason = "runs on the background executor")]
        async move {
            docs.into_iter()
                .filter(|(_, path, _)| {
                    restored.contains(path)
                        || path
                            .canonicalize()
                            .is_ok_and(|path| restored.contains(&path))
                })
                .map(|(id, path, spec)| (id, path.clone(), Document::reload(id, path, spec)))
                .collect()
        },
    )
}

#[cfg(test)]
mod tests {
    use super::{RewindResult, rewind_action, rewind_status};

    #[test]
    fn partial_restore_and_chat_only_actions_require_explicit_confirmation() {
        assert_eq!(rewind_action(2, true, false), "Restore Other Files");
        assert_eq!(rewind_action(2, true, true), "Restore Other Files and Send");
        assert_eq!(rewind_action(0, true, false), "Rewind Chat Only");
        assert_eq!(rewind_action(0, false, false), "Rewind Chat Only");
        assert_eq!(rewind_action(0, false, true), "Rewind Chat and Send");
        assert_eq!(rewind_action(2, false, true), "Restore Files and Send");
    }

    #[test]
    fn rewind_status_reports_unrecorded_tool_changes() {
        let mut result = RewindResult::default();
        assert!(!rewind_status(&result).contains("Unrecorded"));
        result.has_untracked_tools = true;
        assert!(rewind_status(&result).contains("Unrecorded tool changes may still be on disk."));
    }
}
