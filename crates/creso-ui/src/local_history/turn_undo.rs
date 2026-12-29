//! "Undo changes" on a user prompt: restores the files that prompt's agent turn changed while
//! keeping edits made by other agents and by the user.

use std::sync::Arc;

use creso_agents::{ChatMessageRole, LocalSessionId};
use creso_history::{HistoryStore, RevertOutcome, TurnRef};
use creso_kit::{Context, Window};
use creso_ui_agents::editor::AppChats as _;

use super::LocalHistory;
use super::format::{describe_undo_plan, undo_summary};
use super::turn_undo_modal::{TurnUndoModal, modal_title_for_preview};
use crate::agent_registry::AgentRegistry;
use crate::modals::ActiveModal;
use crate::workspace::CresoWorkspace;

impl CresoWorkspace {
    /// Previews and, after confirmation, undoes the file changes of the turn started by the user
    /// prompt `prompt_id`. The conversation itself is left unchanged.
    pub(crate) fn undo_agent_turn_changes(
        &mut self,
        local_id: LocalSessionId,
        prompt_id: u64,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) {
        if !self.config.local_history.enabled {
            self.set_info(super::TURNED_OFF_NOTICE.text());
            cx.notify();
            return;
        }
        let Some(chat_id) = self
            .chat()
            .agent_session(local_id, cx)
            .map(|session| session.chat_id.clone())
        else {
            return;
        };
        let cwd = self.chat().bound_agent_cwd(cx);
        let store = LocalHistory::store(&cwd, cx);
        let turn = TurnRef { chat_id, prompt_id };
        let protected = self.rewind_protected_paths();
        cx.spawn_in(window, async move |this, cx| {
            let executor = cx.background_executor().clone();
            let planner = Arc::clone(&store);
            let plan = executor
                .spawn(async move { planner.plan_turn_revert(&turn, &protected) })
                .await;
            let plan = match plan {
                Ok(plan) => plan,
                Err(err) => {
                    let _ = this.update(cx, |ws, cx| {
                        ws.set_error(tr!(
                            "local_history.turn_undo.could_not_read_the_local_history",
                            err
                        ));
                        cx.notify();
                    });
                    return;
                }
            };
            if plan.file_count() == 0 && plan.conflicts().is_empty() {
                let _ = this.update(cx, |ws, cx| {
                    ws.set_info(tr!(
                        "local_history.turn_undo.no_recorded_file_changes_to_undo"
                    ));
                    cx.notify();
                });
                return;
            }
            if !plan.conflicts().is_empty() {
                let _ = this.update_in(cx, |ws, window, cx| {
                    let focus_handle = cx.focus_handle();
                    let modal = TurnUndoModal::preview(local_id, plan, store, focus_handle.clone());
                    ws.present_modal(
                        ActiveModal::TurnUndo(Box::new(modal)),
                        Some(focus_handle),
                        window,
                        cx,
                    );
                });
                return;
            }
            let Ok(answer) = this.update_in(cx, |_, window, cx| {
                let title = modal_title_for_preview(plan.file_count());
                crate::modals::ConfirmDialog::new("turn-undo", title)
                    .detail(describe_undo_plan(&plan))
                    .secondary(tr!("common.cancel"))
                    .danger(tr!("local_history.shared.undo_changes"))
                    .open(window, cx)
            }) else {
                return;
            };
            if answer.await != Some(1) {
                return;
            }
            let Ok(protected) = this.update(cx, |ws, _| ws.rewind_protected_paths()) else {
                return;
            };
            let apply_store = Arc::clone(&store);
            let outcome = executor
                .spawn(async move { apply_store.apply_revert(plan, &protected) })
                .await;
            let _ = this.update_in(cx, |ws, window, cx| {
                ws.finish_turn_undo(local_id, store, &outcome, window, cx);
            });
        })
        .detach();
    }

    pub(super) fn finish_turn_undo(
        &mut self,
        local_id: LocalSessionId,
        store: Arc<HistoryStore>,
        outcome: &RevertOutcome,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let summary = undo_summary(outcome);
        let cwd = store.root();
        let noted =
            AgentRegistry::with_session_mut(cwd, local_id, true, &mut cx.chats(), |session| {
                session.push_message(ChatMessageRole::System, summary.clone(), Vec::new(), false);
            });
        if noted.is_some() {
            AgentRegistry::persist_live_session(cwd, local_id, &mut cx.chats());
        }
        if !outcome.restored.is_empty() {
            self.refresh_git_async(window, cx);
        }
        if outcome.late_conflicts.is_empty() {
            if matches!(self.modal.active, Some(ActiveModal::TurnUndo(_))) {
                self.modal.active = None;
                self.dismiss_modal(window, cx);
            }
            self.set_info(summary);
        } else {
            self.set_error(summary);
            let focus_handle = cx.focus_handle();
            let modal = TurnUndoModal::late_conflicts(
                store,
                outcome.late_conflicts.clone(),
                focus_handle.clone(),
            );
            self.present_modal(
                ActiveModal::TurnUndo(Box::new(modal)),
                Some(focus_handle),
                window,
                cx,
            );
        }
        cx.notify();
    }
}
