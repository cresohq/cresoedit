//! Message actions for restoring a Codex conversation and its attributable file edits.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::local_history::format::describe_conflicts;
use creso_agents::{ChatMessage, ContextAttachment, LocalSessionId, RewindPlan, RewindResult};
use creso_core::{CoreError, Document, DocumentId};
use creso_kit::component::input::TextareaState;
use creso_kit::{
    App, AppContext, AsyncApp, AsyncWindowContext, Context, Entity, Focusable, WeakEntity, Window,
};

use super::SessionViewUi;
use super::file_picker::FileMenuView;
use super::inline_attachments::{
    build_input_content_from_attachments, extract_prompt_with_inline_attachments,
};
use crate::agent_registry::AgentRegistry;
use crate::workspace::CresoWorkspace;

pub(super) struct RewindEdit {
    pub(super) id: u64,
    pub(super) input: Entity<TextareaState>,
    pub(super) inline_attachments: HashMap<String, ContextAttachment>,
    header_attachments: Vec<ContextAttachment>,
    pub(in crate::agent_panel) file_menu: Entity<FileMenuView>,
}

impl CresoWorkspace {
    pub(super) fn edit_sent_prompt(
        &self,
        local_id: LocalSessionId,
        msg_id: u64,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some((index, text, chips)) = self.agent_session_ref(local_id, cx).and_then(|session| {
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
        let panel = self.agent_panel.downgrade();
        let workspace = cx.weak_entity();
        let file_menu = cx.new(|cx| FileMenuView::new(&input, panel, workspace, window, cx));
        self.update_agent_ui(local_id, cx, |ui| {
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
        local_id: LocalSessionId,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if self
            .agent_session(local_id, cx)
            .is_none_or(|session| session.rewinding)
        {
            return;
        }
        let edit_id = self
            .update_agent_ui(local_id, cx, |ui| ui.rewind_edit.take())
            .flatten()
            .map(|edit| edit.id);
        if let Some(edit_id) = edit_id {
            let msg_idx = self
                .agent_session(local_id, cx)
                .and_then(|s| s.messages.iter().position(|msg| msg.id == edit_id));
            if let Some(index) = msg_idx {
                self.update_agent_ui(local_id, cx, |ui| ui.timeline.set_edit_focus(index, None));
            }
        }
        self.focus_agent_prompt_input(window, cx);
        cx.notify();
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
        let Some((rewinding, is_busy, hub_connected, cwd)) =
            self.agent_session(local_id, cx).map(|s| {
                (
                    s.rewinding,
                    s.run_state.is_busy(),
                    s.hub_connected,
                    s.cwd.clone(),
                )
            })
        else {
            return;
        };
        if rewinding || is_busy || !hub_connected {
            if hub_connected && is_busy {
                self.set_info(tr!("agents.rewind.wait_for_this_chat_to_be"));
                cx.notify();
            }
            return;
        }
        let Some((mut prompt, checkpoints)) =
            self.agent_session(local_id, cx).and_then(|session| {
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
                Some((prompt, checkpoints))
            })
        else {
            return;
        };
        if edit {
            let edited = self.agent_session_ref(local_id, cx).and_then(|session| {
                let edit = session
                    .ui
                    .rewind_edit
                    .as_ref()
                    .filter(|edit| edit.id == msg_id)?;
                let content = edit.input.read(cx).content();
                Some(extract_prompt_with_inline_attachments(
                    &content,
                    &edit.inline_attachments,
                    &edit.header_attachments,
                ))
            });
            let Some((text, attachments)) = edited else {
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
        let bound_cwd = self.bound_agent_cwd(cx);
        AgentRegistry::with_session_mut(&bound_cwd, local_id, true, cx, |s| {
            s.rewinding = true;
        });
        let protected = self.rewind_protected_paths();
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let executor = cx.background_executor().clone();
            let preview = executor
                .spawn(async move { RewindPlan::preview(&cwd, &checkpoints, &protected) })
                .await;
            let outcome = match preview {
                Ok(plan) => confirm_and_rewind(&this, cx, &bound_cwd, local_id, plan, edit).await,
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
            };
            end_rewind(&this, cx, &bound_cwd, local_id, end, reloaded);
        })
        .detach();
    }

    /// True while this window still shows the project at `cwd`.
    fn shows_agent_project(&self, cwd: &Path, cx: &App) -> bool {
        self.bound_agent_cwd(cx) == cwd
    }

    /// Shows the end of a rewind in the window that started it. The chat itself was already
    /// updated by [`AgentRegistry::finish_rewind`].
    fn finish_rewind(
        &mut self,
        cwd: &Path,
        local_id: LocalSessionId,
        end: RewindEnd,
        remaining: usize,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        cx.notify();
        let RewindEnd {
            prompt,
            edit,
            outcome,
        } = end;
        let result = match outcome {
            Ok(Some(result)) => result,
            Ok(None) => return,
            Err(err) => {
                self.set_error(tr!("agents.rewind.could_not_rewind_this_chat", err));
                return;
            }
        };
        self.update_agent_ui(local_id, cx, |ui| show_rewound_chat(ui, remaining));
        if !result.restored.is_empty() {
            self.refresh_git_async(window, cx);
            self.refresh_active_project(window, cx);
        }
        if result.late_conflicts.is_empty() {
            self.set_info(rewind_status(&result));
            if edit
                && AgentRegistry::dispatch_prompt_now(
                    cwd,
                    local_id,
                    &prompt.text,
                    &prompt.context_chips,
                    cx,
                )
            {
                return;
            }
        } else {
            self.set_error(tr!("agents.rewind.chat_rewound_with_new_file_conflicts"));
            // A notice only: nothing waits for the answer.
            drop(
                crate::modals::ConfirmDialog::new(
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
        let can_restore_into_composer = self.active_agent_session_id(cx) == Some(local_id)
            && self
                .agent_state(cx)
                .prompt_input
                .read(cx)
                .value()
                .is_empty()
            && self.agent_session(local_id, cx).is_some_and(|session| {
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
            AgentRegistry::with_session_mut(cwd, local_id, true, cx, |s| {
                s.attachments = header_attachments;
            });
            self.update_agent_state(cx, |agents| agents.inline_attachments = inline_attachments);
            self.agent_state(cx)
                .prompt_input
                .clone()
                .update(cx, |input, cx| input.set_value(content, window, cx));
            self.focus_agent_prompt_input(window, cx);
        } else if edit {
            AgentRegistry::keep_unsent_rewind_prompt(
                cwd,
                local_id,
                &prompt.text,
                prompt.context_chips,
                cx,
            );
        }
    }
}

/// How a rewind ended.
struct RewindEnd {
    /// The prompt the chat was rewound to (with the edited text when `edit`).
    prompt: ChatMessage,
    edit: bool,
    outcome: Result<Option<RewindResult>, String>,
}

/// Ends a rewind in the project it started in, also when its window closed or switched projects
/// meanwhile: the chat is updated and unlocked first, then the window shows the result if it
/// still shows that project.
fn end_rewind(
    this: &WeakEntity<CresoWorkspace>,
    cx: &mut AsyncWindowContext,
    cwd: &Path,
    local_id: LocalSessionId,
    end: RewindEnd,
    reloaded: Vec<ReloadedDocument>,
) {
    let rewound_from = matches!(end.outcome, Ok(Some(_))).then_some(end.prompt.id);
    let (remaining, chat_id) = AsyncApp::update(cx, |cx| {
        let remaining = AgentRegistry::finish_rewind(cwd, local_id, rewound_from, cx);
        let chat_id = cx
            .try_global::<AgentRegistry>()
            .and_then(|reg| reg.workspace(cwd)?.session(local_id))
            .map(|session| session.chat_id.clone());
        (remaining, chat_id)
    });
    let shown = this
        .update_in(cx, |ws, _, cx| ws.shows_agent_project(cwd, cx))
        .unwrap_or(false);
    if shown {
        let _ = this.update_in(cx, |ws, window, cx| {
            // Restored files are on disk even when the chat is gone: open tabs must show them.
            for (id, path, result) in reloaded {
                ws.reload_worktree_document(id, &path, result, window, cx);
            }
            if let Some(remaining) = remaining {
                ws.finish_rewind(cwd, local_id, end, remaining, window, cx);
            }
        });
        return;
    }
    // A window that switched projects keeps its view of the chat for when it switches back.
    if let (Some(remaining), Some(chat_id)) =
        (remaining.filter(|_| rewound_from.is_some()), chat_id)
    {
        let _ = this.update_in(cx, |ws, _, cx| {
            ws.update_agent_state(cx, |agents| {
                if let Some(ui) = agents.ui_by_chat.get_mut(&chat_id) {
                    show_rewound_chat(ui, remaining);
                }
            });
        });
    }
    AsyncApp::update(cx, |cx| {
        if remaining.is_some() {
            finish_detached_rewind(cwd, local_id, &end, cx);
        }
        AgentRegistry::evict_if_unused(cwd, cx);
    });
}

/// Drops the finished edit and scrolls a rewound chat with `remaining` messages to its end.
fn show_rewound_chat(ui: &mut SessionViewUi, remaining: usize) {
    ui.timeline.sync_message_count(remaining);
    ui.rewind_edit = None;
    ui.pin_timeline_to_bottom();
}

/// Ends a rewind whose window closed or now shows another project: an edited prompt is still
/// sent, or kept in the chat when it cannot be.
fn finish_detached_rewind(cwd: &Path, local_id: LocalSessionId, end: &RewindEnd, cx: &mut App) {
    if end.edit
        && let Ok(Some(result)) = &end.outcome
    {
        AgentRegistry::send_or_keep_rewind_prompt(
            cwd,
            local_id,
            &end.prompt.text,
            &end.prompt.context_chips,
            result.late_conflicts.is_empty(),
            cx,
        );
    }
}

fn confirm_rewind(
    plan: &RewindPlan,
    edit: bool,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) -> impl Future<Output = bool> + use<> {
    let mut detail = tr!(
        "agents.rewind.this_removes_the_selected_prompt_and",
        file_count = plan.file_count()
    );
    if plan.has_untracked_tools() {
        detail.push_str(tr!("agents.rewind.shell_commands_and_other_tools_may"));
    }
    if !plan.conflicts().is_empty() {
        detail.push_str(tr!("agents.rewind.files_to_leave_as_they_are"));
        detail.push_str(&describe_conflicts(
            plan.conflicts()
                .iter()
                .map(|conflict| (conflict.path.as_path(), &conflict.reason)),
        ));
    }
    let action = rewind_action(plan.file_count(), !plan.conflicts().is_empty(), edit);
    let answer = crate::modals::ConfirmDialog::new(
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
    this: &WeakEntity<CresoWorkspace>,
    cx: &mut AsyncWindowContext,
    cwd: &Path,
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
        // Confirming after this window switched projects cancels: its open files belong to the
        // other project now.
        let Ok(Some(protected)) = this.update_in(cx, |ws, _, cx| {
            ws.agent_session(local_id, cx)
                .filter(|session| session.rewinding && ws.shows_agent_project(cwd, cx))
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
        let Ok(request) = this.update_in(cx, |_, _, cx| {
            AgentRegistry::rewind_session(local_id, plan, cx)
        }) else {
            return Ok(None);
        };
        let reply = request.map_err(|err| err.to_string())?;
        let confirmed = reply
            .recv()
            .await
            .map_err(|_| String::from(tr!("agents.rewind.codex_disconnected_while_rewinding_the")))?
            .map_err(|err| err.to_string())?;
        let protected = this
            .update_in(cx, |ws, _, cx| {
                ws.shows_agent_project(cwd, cx)
                    .then(|| ws.rewind_protected_paths())
            })
            .ok()
            .flatten()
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
    cwd: &Path,
    restored: Vec<PathBuf>,
) -> impl Future<Output = Vec<ReloadedDocument>> + use<> {
    let docs = this
        .update_in(cx, |ws, _, cx| {
            if !ws.shows_agent_project(cwd, cx) {
                return Vec::new();
            }
            ws.tabs
                .documents()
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
