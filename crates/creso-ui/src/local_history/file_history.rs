//! Local History dialog: every recorded version of a file, who changed it, a diff against the
//! current file, and restoring a version.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

use creso_history::{HistoryStore, TimelineEntry};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::diff::{Diff, DiffFile, DiffMode, DiffState};
use gpui_kit::component::{ActiveTheme, Disableable as _, Sizable};
use gpui_kit::{
    AppContext, Context, Entity, FocusHandle, InteractiveElement, IntoElement, KeyDownEvent,
    ParentElement, ScrollHandle, StatefulInteractiveElement, Styled, Window, div, px,
};
use jiff::tz::TimeZone;

use super::LocalHistory;
use super::format::{entry_stats, entry_time, entry_title};
use super::turn_undo_modal::TurnUndoModal;
use crate::modals::{ActiveModal, modal_card};
use crate::workspace::CresoWorkspace;

/// Versions listed in the dialog (newest first).
const TIMELINE_LIMIT: usize = 300;
const LIST_HEIGHT: f32 = 520.0;

static NEXT_HISTORY_MODAL_ID: AtomicU64 = AtomicU64::new(1);

fn next_history_modal_id() -> u64 {
    NEXT_HISTORY_MODAL_ID.fetch_add(1, Ordering::Relaxed)
}

/// Stashed turn-undo modal to return to after closing or restoring in Local History.
struct TurnUndoReturn {
    modal: TurnUndoModal,
    conflict_rel_path: PathBuf,
}

/// State of the open Local History dialog.
pub(crate) struct LocalHistoryModal {
    id: u64,
    path: PathBuf,
    file_name: String,
    store: Arc<HistoryStore>,
    entries: Vec<TimelineEntry>,
    pub(crate) selected_index: usize,
    pub(crate) scroll: ScrollHandle,
    pub(crate) focus_handle: FocusHandle,
    preview: Preview,
    restoring: bool,
    return_to: Option<TurnUndoReturn>,
}

enum Preview {
    Loading(u64),
    Diff(u64, Entity<DiffState>),
    Note(u64, String),
}

impl Preview {
    const fn version(&self) -> u64 {
        match self {
            Self::Loading(id) | Self::Diff(id, _) | Self::Note(id, _) => *id,
        }
    }
}

impl LocalHistoryModal {
    pub(crate) const fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether closing or restoring in this dialog returns to a turn-undo modal.
    pub(crate) const fn has_return_target(&self) -> bool {
        self.return_to.is_some()
    }

    fn selected(&self) -> Option<&TimelineEntry> {
        self.entries.get(
            self.selected_index
                .min(self.entries.len().saturating_sub(1)),
        )
    }
}

impl CresoWorkspace {
    /// Opens the Local History dialog for `path` (a file inside the open project).
    pub(crate) fn show_local_history(
        &mut self,
        path: PathBuf,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) {
        if !self.config.local_history.enabled {
            self.set_info(super::TURNED_OFF_NOTICE.text());
            cx.notify();
            return;
        }
        let Some(root) = self
            .explorer
            .tree
            .as_ref()
            .map(|tree| tree.root_path.clone())
        else {
            self.set_info(tr!("local_history.file_history.open_a_project_to_use_its"));
            cx.notify();
            return;
        };
        cx.spawn_in(window, async move |this, cx| {
            let store = LocalHistory::store_for(root, cx).await;
            let reader = Arc::clone(&store);
            let lookup = path.clone();
            let entries = cx
                .background_executor()
                .spawn(async move { reader.timeline(&lookup, TIMELINE_LIMIT) })
                .await;
            let _ = this.update_in(cx, |ws, window, cx| {
                let file_name = file_display_name(&path);
                match entries {
                    Ok(entries) if !entries.is_empty() => {
                        ws.present_local_history_modal(
                            path, file_name, store, entries, None, window, cx,
                        );
                    }
                    Ok(_) => ws.set_info(ws.empty_history_notice(&path, &file_name)),
                    Err(err) => ws.set_error(err.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Opens the Local History dialog for a conflicted file from the active turn-undo modal,
    /// returning to that modal when closed or after a version is restored.
    pub(crate) fn show_local_history_for_turn_undo(
        &mut self,
        conflict_rel_path: PathBuf,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(ActiveModal::TurnUndo(modal)) = &mut self.modal.active else {
            return;
        };
        let Some((modal_id, request_id)) = modal.begin_loading_history(conflict_rel_path.clone())
        else {
            return;
        };
        let store = modal.store();
        let abs_path = modal.conflict_abs_path(&conflict_rel_path);
        cx.notify();

        cx.spawn_in(window, async move |this, cx| {
            let reader = Arc::clone(&store);
            let lookup = abs_path.clone();
            let entries = cx
                .background_executor()
                .spawn(async move { reader.timeline(&lookup, TIMELINE_LIMIT) })
                .await;
            let _ = this.update_in(cx, |ws, window, cx| {
                let still_matching = matches!(
                    &ws.modal.active,
                    Some(ActiveModal::TurnUndo(turn_modal))
                        if turn_modal.matches_history_request(modal_id, request_id)
                );
                if !still_matching {
                    return;
                }
                let file_name = file_display_name(&abs_path);
                match entries {
                    Ok(entries) if !entries.is_empty() => {
                        let return_to = match ws.modal.active.take() {
                            Some(ActiveModal::TurnUndo(mut turn_modal)) => {
                                turn_modal.clear_loading_history();
                                Some(TurnUndoReturn {
                                    modal: *turn_modal,
                                    conflict_rel_path,
                                })
                            }
                            other => {
                                ws.modal.active = other;
                                None
                            }
                        };
                        ws.present_local_history_modal(
                            abs_path, file_name, store, entries, return_to, window, cx,
                        );
                    }
                    Ok(_) => {
                        let notice = ws.empty_history_notice(&abs_path, &file_name);
                        if let Some(ActiveModal::TurnUndo(turn_modal)) = &mut ws.modal.active {
                            turn_modal.clear_loading_history();
                            turn_modal.set_notice(Some(notice.clone()));
                        }
                        ws.set_info(notice);
                    }
                    Err(err) => {
                        let notice = err.to_string();
                        if let Some(ActiveModal::TurnUndo(turn_modal)) = &mut ws.modal.active {
                            turn_modal.clear_loading_history();
                            turn_modal.set_notice(Some(notice.clone()));
                        }
                        ws.set_error(notice);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "modal construction passes the resolved path, display name, store, entries, optional return target, and GPUI handles"
    )]
    fn present_local_history_modal(
        &mut self,
        path: PathBuf,
        file_name: String,
        store: Arc<HistoryStore>,
        entries: Vec<TimelineEntry>,
        return_to: Option<TurnUndoReturn>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let focus_handle = cx.focus_handle();
        let modal = LocalHistoryModal {
            id: next_history_modal_id(),
            path,
            file_name,
            store,
            entries,
            selected_index: 0,
            scroll: ScrollHandle::new(),
            focus_handle: focus_handle.clone(),
            preview: Preview::Note(u64::MAX, String::new()),
            restoring: false,
            return_to,
        };
        self.present_modal(
            ActiveModal::LocalHistory(Box::new(modal)),
            Some(focus_handle),
            window,
            cx,
        );
        self.load_local_history_preview(window, cx);
    }

    /// Closes Local History, returning to its parent turn-undo modal when opened from one.
    pub(crate) fn close_local_history_modal(
        &mut self,
        restored_in_history: bool,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let return_to = match &mut self.modal.active {
            Some(ActiveModal::LocalHistory(modal)) => modal.return_to.take(),
            _ => None,
        };
        if let Some(mut ret) = return_to {
            if restored_in_history {
                ret.modal.mark_restored(ret.conflict_rel_path);
            }
            let focus_handle = ret.modal.focus_handle();
            self.present_modal(
                ActiveModal::TurnUndo(Box::new(ret.modal)),
                Some(focus_handle),
                window,
                cx,
            );
            return;
        }
        self.dismiss_modal(window, cx);
    }

    fn empty_history_notice(&self, path: &Path, file_name: &str) -> String {
        self.tabs
            .document_id_for_path(path)
            .and_then(|id| self.tabs.document(id))
            .map(creso_core::Document::encoding)
            .filter(|encoding| !encoding.is_utf8())
            .map_or_else(
                || {
                    tr!(
                        "local_history.file_history.no_local_history_for_yet_versions",
                        file_name
                    )
                },
                |encoding| {
                    tr!(
                        "local_history.file_history.local_history_only_records_utf_8",
                        file_name,
                        encoding
                    )
                },
            )
    }

    /// Opens the dialog for the active editor tab.
    pub(crate) fn show_active_file_history(
        &mut self,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let path = self
            .tabs
            .active_document()
            .and_then(|doc| doc.path())
            .map(PathBuf::from);
        if let Some(path) = path {
            self.show_local_history(path, window, cx);
        } else {
            self.set_info(tr!("local_history.file_history.open_a_saved_file_to_see"));
            cx.notify();
        }
    }

    /// Opens the dialog for the file targeted by the latest Explorer or tab context menu.
    pub(crate) fn show_context_file_history(
        &mut self,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        match self.context_menu_path() {
            Some(path) => self.show_local_history(path, window, cx),
            None => self.show_active_file_history(window, cx),
        }
    }

    fn local_history_modal(&mut self) -> Option<&mut LocalHistoryModal> {
        match &mut self.modal.active {
            Some(ActiveModal::LocalHistory(modal)) => Some(modal),
            _ => None,
        }
    }

    /// Loads the diff between the selected version and the current file.
    pub(crate) fn load_local_history_preview(
        &mut self,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(modal) = self.local_history_modal() else {
            return;
        };
        let Some(version_id) = modal.selected().map(|entry| entry.version_id) else {
            return;
        };
        if modal.preview.version() == version_id {
            return;
        }
        modal.preview = Preview::Loading(version_id);
        let store = Arc::clone(&modal.store);
        let path = modal.path.clone();
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let diff_text = cx
                .background_executor()
                .spawn(async move { store.compare_with_current(&path, version_id) })
                .await;
            let _ = this.update(cx, |ws, cx| {
                let preview = match diff_text {
                    Ok(text) if text.is_empty() => Preview::Note(
                        version_id,
                        String::from(tr!("local_history.file_history.same_as_the_current_file")),
                    ),
                    Ok(text) => match DiffFile::parse(&text) {
                        Ok(files) => Preview::Diff(
                            version_id,
                            cx.new(|cx| DiffState::new(files, cx).with_mode(DiffMode::Unified)),
                        ),
                        Err(err) => Preview::Note(version_id, err.to_string()),
                    },
                    Err(err) => Preview::Note(version_id, err.to_string()),
                };
                if let Some(modal) = ws.local_history_modal()
                    && matches!(modal.preview, Preview::Loading(id) if id == version_id)
                {
                    modal.preview = preview;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn select_local_history_entry(
        &mut self,
        index: usize,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) {
        if let Some(modal) = self.local_history_modal() {
            modal.selected_index = index.min(modal.len().saturating_sub(1));
            modal.scroll.scroll_to_item(modal.selected_index);
        }
        self.load_local_history_preview(window, cx);
    }

    /// Arrow keys select versions, Enter restores, Escape closes.
    pub(crate) fn handle_local_history_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> bool {
        let Some(selected) = self.local_history_modal().map(|modal| modal.selected_index) else {
            return false;
        };
        let modifiers = &event.keystroke.modifiers;
        if modifiers.control || modifiers.alt || modifiers.platform {
            return false;
        }
        match event.keystroke.key.as_str() {
            "up" => self.select_local_history_entry(selected.saturating_sub(1), window, cx),
            "down" => self.select_local_history_entry(selected + 1, window, cx),
            "enter" => self.restore_selected_local_history(window, cx),
            "escape" => self.close_local_history_modal(false, window, cx),
            _ => return false,
        }
        cx.stop_propagation();
        window.prevent_default();
        true
    }

    fn restore_selected_local_history(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let Some(modal) = self.local_history_modal() else {
            return;
        };
        if modal.restoring {
            return;
        }
        let Some(entry) = modal.selected().cloned() else {
            return;
        };
        modal.restoring = true;
        let modal_id = modal.id;
        let parent_turn_undo = modal
            .return_to
            .as_ref()
            .map(|ret| (ret.modal.id(), ret.conflict_rel_path.clone()));
        let store = Arc::clone(&modal.store);
        let path = modal.path.clone();
        let file_name = modal.file_name.clone();
        let when = entry_time(entry.at, SystemTime::now(), &TimeZone::system());
        let detail = tr!(
            "local_history.file_history.is_replaced_with_the_version_from",
            file_name,
            when
        );
        cx.notify();
        let answer = crate::modals::ConfirmDialog::new(
            "restore-version",
            tr!("local_history.file_history.restore_this_version_2"),
        )
        .detail(detail)
        .secondary(tr!("common.cancel"))
        .danger(tr!("local_history.file_history.restore"))
        .open(window, cx);
        cx.spawn_in(window, async move |this, cx| {
            if answer.await != Some(1) {
                let _ = this.update(cx, |ws, cx| {
                    if let Some(ActiveModal::LocalHistory(m)) = &mut ws.modal.active
                        && m.id == modal_id
                    {
                        m.restoring = false;
                        cx.notify();
                    }
                });
                return;
            }
            let Ok(protected) = this.update(cx, |ws, _| ws.rewind_protected_paths()) else {
                return;
            };
            let result = cx
                .background_executor()
                .spawn(async move { store.restore_version(&path, entry.version_id, &protected) })
                .await;
            let _ = this.update_in(cx, |ws, window, cx| {
                match result {
                    Ok(_) => {
                        match &mut ws.modal.active {
                            Some(ActiveModal::LocalHistory(m)) if m.id == modal_id => {
                                ws.close_local_history_modal(true, window, cx);
                            }
                            Some(ActiveModal::TurnUndo(turn_modal)) => {
                                if let Some((parent_id, rel_path)) = parent_turn_undo
                                    && turn_modal.id() == parent_id
                                {
                                    turn_modal.mark_restored(rel_path);
                                }
                            }
                            _ => {}
                        }
                        ws.set_info(tr!(
                            "local_history.file_history.restored_to_the_version_from",
                            file_name,
                            when
                        ));
                        ws.refresh_git_async(window, cx);
                    }
                    Err(err) => {
                        if let Some(ActiveModal::LocalHistory(m)) = &mut ws.modal.active
                            && m.id == modal_id
                        {
                            m.restoring = false;
                        }
                        ws.set_error(tr!(
                            "local_history.file_history.could_not_restore",
                            file_name,
                            err
                        ));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn render_local_history_card(
        modal: &LocalHistoryModal,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let now = SystemTime::now();
        let tz = TimeZone::system();
        let selected = modal.selected_index.min(modal.len().saturating_sub(1));

        let mut list = div()
            .id("local-history-list")
            .flex()
            .flex_col()
            .gap_0p5()
            .p_2()
            .w(px(340.0))
            .h(px(LIST_HEIGHT))
            .flex_none()
            .overflow_y_scroll()
            .track_scroll(&modal.scroll)
            .border_r_1()
            .border_color(theme.border);
        for (index, entry) in modal.entries.iter().enumerate() {
            list = list.child(Self::render_local_history_row(
                index,
                entry,
                index == selected,
                (now, &tz),
                cx,
            ));
        }

        let preview = match &modal.preview {
            Preview::Diff(_, state) => div().size_full().child(
                Diff::new(state)
                    .line_number(true)
                    .syntax_highlight(true)
                    .header_visible(false)
                    .size_full(),
            ),
            Preview::Loading(_) => preview_note(tr!("common.loading"), cx),
            Preview::Note(_, note) => preview_note(note, cx),
        };

        let esc_hint = if modal.has_return_target() {
            tr!("local_history.file_history.esc_returns")
        } else {
            tr!("local_history.shared.esc")
        };
        let subtitle = tr!(
            "local_history.file_history.version_s_compared_with_the_current",
            count = modal.len(),
            esc_hint
        );
        modal_card(
            "local-history-card",
            1100.0,
            tr!(
                "local_history.file_history.local_history",
                modal = modal.file_name
            ),
            Some(subtitle),
            Some(&modal.focus_handle),
            cx,
        )
        .child(
            div()
                .flex()
                .flex_row()
                .h(px(LIST_HEIGHT))
                .child(list)
                .child(div().flex_1().min_w_0().h_full().child(preview)),
        )
        .child(render_footer(modal, cx))
    }

    fn render_local_history_row(
        index: usize,
        entry: &TimelineEntry,
        is_selected: bool,
        (now, tz): (SystemTime, &TimeZone),
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let surface = theme.sidebar_accent;
        div()
            .id(("local-history-row", index))
            .flex()
            .flex_col()
            .gap_0p5()
            .px_3()
            .py_1p5()
            .rounded_md()
            .cursor_pointer()
            .when_selected(is_selected, surface)
            .hover(move |style| style.bg(surface))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.select_local_history_entry(index, window, cx);
            }))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .justify_between()
                    .gap_2()
                    .text_sm()
                    .child(entry_time(entry.at, now, tz))
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(entry_stats(entry)),
                    ),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .truncate()
                    .child(entry_title(entry)),
            )
    }
}

fn file_display_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

fn preview_note(note: &str, cx: &Context<'_, CresoWorkspace>) -> gpui_kit::Div {
    div()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .text_sm()
        .text_color(cx.theme().muted_foreground)
        .child(note.to_owned())
}

trait SelectedSurface {
    fn when_selected(self, selected: bool, surface: gpui_kit::Hsla) -> Self;
}

impl SelectedSurface for gpui_kit::Stateful<gpui_kit::Div> {
    fn when_selected(self, selected: bool, surface: gpui_kit::Hsla) -> Self {
        if selected { self.bg(surface) } else { self }
    }
}

fn render_footer(modal: &LocalHistoryModal, cx: &Context<'_, CresoWorkspace>) -> impl IntoElement {
    div()
        .flex()
        .flex_row()
        .justify_end()
        .gap_2()
        .p_2()
        .border_t_1()
        .border_color(cx.theme().border)
        .child(
            Button::new("local-history-close")
                .small()
                .ghost()
                .label(if modal.has_return_target() {
                    tr!("common.back")
                } else {
                    tr!("common.close")
                })
                .on_click(cx.listener(|this, _, window, cx| {
                    this.close_local_history_modal(false, window, cx);
                })),
        )
        .child(
            Button::new("local-history-restore")
                .small()
                .primary()
                .label(if modal.restoring {
                    tr!("local_history.file_history.restoring")
                } else {
                    tr!("local_history.file_history.restore_this_version")
                })
                .disabled(modal.restoring)
                .on_click(cx.listener(|this, _, window, cx| {
                    this.restore_selected_local_history(window, cx);
                })),
        )
}
