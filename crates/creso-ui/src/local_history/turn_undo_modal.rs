//! In-app modal for undoing an agent turn when one or more files have conflicts.
//!
//! Lists the files that will be restored and the conflicted/skipped files in a scrollable view.
//! Each conflicted file has an **Open Local History** action that opens
//! [`super::LocalHistoryModal`] and returns here when closed or after restoring a version.

mod state;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use creso_agents::LocalSessionId;
use creso_history::{HistoryStore, RevertConflict, RevertPlan};
use creso_kit::component::button::{Button, ButtonVariants as _};
use creso_kit::component::{ActiveTheme, Disableable as _, Sizable};
use creso_kit::{
    Context, Div, FocusHandle, FontWeight, InteractiveElement, IntoElement, KeyDownEvent,
    ParentElement, ScrollHandle, StatefulInteractiveElement, Styled, Window, div, px,
};

use crate::modals::{ActiveModal, modal_card};
use crate::workspace::CresoWorkspace;
use state::TurnUndoState;
pub(crate) use state::modal_title_for_preview;

/// Maximum height of the scrollable file list inside the turn-undo modal.
const LIST_MAX_HEIGHT: f32 = 460.0;
const MODAL_WIDTH: f32 = 700.0;

/// State of the open turn-undo conflict modal.
pub(crate) struct TurnUndoModal {
    state: TurnUndoState,
    scroll: ScrollHandle,
    focus_handle: FocusHandle,
}

impl TurnUndoModal {
    /// Builds a conflict-aware preview modal for `plan`.
    pub(crate) fn preview(
        local_id: LocalSessionId,
        plan: RevertPlan,
        store: Arc<HistoryStore>,
        focus_handle: FocusHandle,
    ) -> Self {
        Self {
            state: TurnUndoState::preview(local_id, plan, store),
            scroll: ScrollHandle::new(),
            focus_handle,
        }
    }

    /// Builds a follow-up modal listing files that changed between preview and apply.
    pub(crate) fn late_conflicts(
        store: Arc<HistoryStore>,
        conflicts: Vec<RevertConflict>,
        focus_handle: FocusHandle,
    ) -> Self {
        Self {
            state: TurnUndoState::late_conflicts(store, conflicts),
            scroll: ScrollHandle::new(),
            focus_handle,
        }
    }

    /// Unique identifier for matching async completions back to this modal instance.
    pub(crate) const fn id(&self) -> u64 {
        self.state.id()
    }

    /// Focus handle for transferring keyboard focus back when returning from Local History.
    pub(crate) fn focus_handle(&self) -> FocusHandle {
        self.focus_handle.clone()
    }

    /// History store for the project/worktree this turn belongs to.
    pub(crate) fn store(&self) -> Arc<HistoryStore> {
        self.state.store()
    }

    /// Resolves a project-relative conflict path against this modal's history store root.
    pub(crate) fn conflict_abs_path(&self, rel_path: &Path) -> PathBuf {
        self.state.conflict_abs_path(rel_path)
    }

    /// Whether `apply_revert` is currently running for this modal's plan.
    pub(crate) const fn is_applying(&self) -> bool {
        self.state.is_applying()
    }

    /// Starts loading Local History for `rel_path`, returning `(modal_id, request_id)` unless
    /// an apply or another history load is already in flight.
    pub(crate) fn begin_loading_history(&mut self, rel_path: PathBuf) -> Option<(u64, u64)> {
        self.state.begin_loading_history(rel_path)
    }

    /// Whether this modal still owns the in-flight Local History load `(modal_id, request_id)`.
    pub(crate) fn matches_history_request(&self, modal_id: u64, request_id: u64) -> bool {
        self.state.matches_history_request(modal_id, request_id)
    }

    /// Clears any in-flight Local History load indicator.
    pub(crate) fn clear_loading_history(&mut self) {
        self.state.clear_loading_history();
    }

    /// Marks `rel_path` as restored from Local History during this modal session.
    pub(crate) fn mark_restored(&mut self, rel_path: PathBuf) {
        self.state.mark_restored(rel_path);
    }

    /// Whether `rel_path` was already restored via Local History during this modal session.
    #[cfg(test)]
    pub(crate) fn is_restored(&self, rel_path: &Path) -> bool {
        self.state.is_restored(rel_path)
    }

    /// Current inline notice, if any.
    #[cfg(test)]
    pub(crate) fn notice(&self) -> Option<&str> {
        self.state.notice()
    }

    /// Number of conflicted/skipped files currently listed.
    #[cfg(test)]
    pub(crate) fn conflict_count(&self) -> usize {
        self.state.conflicts().len()
    }

    /// Whether the modal currently offers an Undo Changes apply button.
    #[cfg(test)]
    pub(crate) const fn has_apply_action(&self) -> bool {
        self.state.has_apply_action()
    }

    /// Shows an inline notice inside the modal (for example when a file has no recorded history).
    pub(crate) fn set_notice(&mut self, notice: Option<String>) {
        self.state.set_notice(notice);
    }
}

/// Handles `Escape` while the turn-undo conflict modal is open.
pub(crate) fn handle_turn_undo_key_down(
    ws: &mut CresoWorkspace,
    event: &KeyDownEvent,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) -> bool {
    let Some(ActiveModal::TurnUndo(modal)) = &ws.modal.active else {
        return false;
    };
    let modifiers = &event.keystroke.modifiers;
    if modifiers.control || modifiers.alt || modifiers.platform {
        return false;
    }
    if event.keystroke.key.eq_ignore_ascii_case("escape") {
        if !modal.is_applying() {
            ws.dismiss_modal(window, cx);
        }
        cx.stop_propagation();
        window.prevent_default();
        return true;
    }
    false
}

/// Confirms the turn-undo modal and runs `apply_revert` on the background executor.
pub(crate) fn confirm_turn_undo_modal(
    ws: &mut CresoWorkspace,
    window: &Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let Some(ActiveModal::TurnUndo(modal)) = &mut ws.modal.active else {
        return;
    };
    let Some((local_id, plan, store)) = modal.state.take_apply_payload() else {
        return;
    };
    modal.set_notice(None);
    let protected = ws.rewind_protected_paths();
    cx.notify();
    cx.spawn_in(window, async move |this, cx| {
        let apply_store = Arc::clone(&store);
        let outcome = cx
            .background_executor()
            .spawn(async move { apply_store.apply_revert(plan, &protected) })
            .await;
        let _ = this.update_in(cx, |ws, window, cx| {
            ws.finish_turn_undo(local_id, store, &outcome, window, cx);
        });
    })
    .detach();
}

/// Renders the turn-undo conflict modal card.
pub(crate) fn render_turn_undo_card(
    modal: &TurnUndoModal,
    cx: &Context<'_, CresoWorkspace>,
) -> impl IntoElement {
    let theme = cx.theme();
    let state = &modal.state;
    let restore_paths = state.restore_paths();
    let conflicts = state.conflicts();
    let shared_changes = state.shared_changes();
    let applying = state.is_applying();
    let loading_path = state.loading_history_path();
    let busy = applying || loading_path.is_some();

    let mut body = div()
        .id("turn-undo-list")
        .flex()
        .flex_col()
        .gap_4()
        .p_4()
        .max_h(px(LIST_MAX_HEIGHT))
        .overflow_y_scroll()
        .track_scroll(&modal.scroll);

    if !restore_paths.is_empty() {
        body = body.child(render_restore_section(restore_paths, shared_changes, cx));
    }

    body = body.child(render_conflicts_section(
        conflicts,
        state.restored_paths(),
        loading_path,
        applying,
        cx,
    ));

    let mut footer = div()
        .flex()
        .flex_row()
        .justify_end()
        .gap_2()
        .px_4()
        .py_2p5()
        .border_t_1()
        .border_color(theme.border);

    if state.has_apply_action() {
        footer = footer
            .child(
                Button::new("turn-undo-cancel")
                    .small()
                    .ghost()
                    .label(tr!("common.cancel"))
                    .disabled(applying)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.dismiss_modal(window, cx);
                    })),
            )
            .child(
                Button::new("turn-undo-confirm")
                    .small()
                    .primary()
                    .label(if applying {
                        tr!("local_history.turn_undo_modal.undoing")
                    } else {
                        tr!("local_history.shared.undo_changes")
                    })
                    .disabled(busy)
                    .on_click(cx.listener(|this, _, window, cx| {
                        confirm_turn_undo_modal(this, window, cx);
                    })),
            );
    } else {
        footer = footer.child(
            Button::new("turn-undo-close")
                .small()
                .primary()
                .label(tr!("common.close"))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.dismiss_modal(window, cx);
                })),
        );
    }

    let mut card = modal_card(
        "turn-undo-card",
        MODAL_WIDTH,
        state.title(),
        Some(state.subtitle()),
        Some(&modal.focus_handle),
        cx,
    );

    if let Some(notice) = state.notice() {
        card = card.child(
            div()
                .px_4()
                .py_2()
                .bg(theme.secondary)
                .border_b_1()
                .border_color(theme.border)
                .text_xs()
                .text_color(theme.foreground)
                .child(notice.to_owned()),
        );
    }

    card.child(body).child(footer)
}

fn render_restore_section(
    restore_paths: &[PathBuf],
    shared_changes: usize,
    cx: &Context<'_, CresoWorkspace>,
) -> Div {
    let theme = cx.theme();
    let mut section = div().flex().flex_col().gap_1p5().child(
        div()
            .flex()
            .flex_col()
            .gap_0p5()
            .child(
                div()
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.foreground)
                    .child(tr!(
                        "local_history.turn_undo_modal.will_restore",
                        count = restore_paths.len()
                    )),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(tr!(
                        "local_history.turn_undo_modal.changes_made_by_other_agents_or"
                    )),
            ),
    );

    let mut list = div()
        .flex()
        .flex_col()
        .gap_1()
        .px_3()
        .py_2()
        .rounded_md()
        .border_1()
        .border_color(theme.border);
    for path in restore_paths {
        list = list.child(
            div()
                .text_xs()
                .text_color(theme.foreground)
                .truncate()
                .child(format!("• {}", path.display())),
        );
    }
    section = section.child(list);

    if shared_changes > 0 {
        section = section.child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(tr!(
                    "local_history.turn_undo_modal.change_s_happened_while_another_agent",
                    shared_changes
                )),
        );
    }
    section
}

fn render_conflicts_section(
    conflicts: &[RevertConflict],
    restored_paths: &BTreeSet<PathBuf>,
    loading_path: Option<&Path>,
    applying: bool,
    cx: &Context<'_, CresoWorkspace>,
) -> Div {
    let theme = cx.theme();
    let section = div().flex().flex_col().gap_1p5().child(
        div()
            .flex()
            .flex_col()
            .gap_0p5()
            .child(
                div()
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.foreground)
                    .child(tr!(
                        "local_history.turn_undo_modal.left_as_they_are",
                        count = conflicts.len()
                    )),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(tr!(
                        "local_history.turn_undo_modal.open_local_history_on_any_file"
                    )),
            ),
    );

    let mut rows = div().flex().flex_col().gap_1p5();
    for (index, conflict) in conflicts.iter().enumerate() {
        rows = rows.child(render_conflict_row(
            index,
            conflict,
            restored_paths.contains(&conflict.path),
            loading_path,
            applying,
            cx,
        ));
    }
    section.child(rows)
}

fn render_conflict_row(
    index: usize,
    conflict: &RevertConflict,
    is_restored: bool,
    loading_path: Option<&Path>,
    applying: bool,
    cx: &Context<'_, CresoWorkspace>,
) -> impl IntoElement {
    let theme = cx.theme();
    let rel_path = conflict.path.clone();
    let is_loading = loading_path == Some(conflict.path.as_path());
    let any_loading = loading_path.is_some();

    let mut title_row = div()
        .flex()
        .flex_row()
        .items_center()
        .gap_2()
        .min_w_0()
        .child(
            div()
                .text_xs()
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme.foreground)
                .truncate()
                .child(conflict.path.display().to_string()),
        );

    if is_restored {
        title_row = title_row.child(
            div()
                .flex_none()
                .px_1p5()
                .py_0p5()
                .rounded_sm()
                .bg(theme.secondary)
                .text_xs()
                .text_color(theme.primary)
                .child(tr!("local_history.turn_undo_modal.restored")),
        );
    }

    let button_label = if is_loading {
        tr!("local_history.turn_undo_modal.opening")
    } else {
        tr!("local_history.turn_undo_modal.open_local_history")
    };

    div()
        .id(("turn-undo-conflict-row", index))
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_3()
        .px_3()
        .py_2()
        .rounded_md()
        .border_1()
        .border_color(theme.border)
        .child(
            div()
                .flex()
                .flex_col()
                .gap_0p5()
                .flex_1()
                .min_w_0()
                .child(title_row)
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(conflict.reason.clone()),
                ),
        )
        .child(
            div().flex_none().child(
                Button::new(("turn-undo-open-history", index))
                    .xsmall()
                    .secondary()
                    .label(button_label)
                    .disabled(applying || any_loading)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.show_local_history_for_turn_undo(rel_path.clone(), window, cx);
                    })),
            ),
        )
}

#[cfg(test)]
mod tests;
