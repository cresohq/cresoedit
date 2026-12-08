//! Local History dialog: every recorded version of a file, who changed it, a diff against the
//! current file, and restoring a version.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::SystemTime;

use creso_history::{HistoryStore, TimelineEntry};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::diff::{Diff, DiffFile, DiffMode, DiffState};
use gpui_kit::component::{ActiveTheme, Sizable};
use gpui_kit::{
    AppContext, Context, Entity, FocusHandle, InteractiveElement, IntoElement, KeyDownEvent,
    ParentElement, PromptLevel, ScrollHandle, StatefulInteractiveElement, Styled, Window, div, px,
};
use jiff::tz::TimeZone;

use super::LocalHistory;
use super::format::{entry_stats, entry_time, entry_title};
use crate::modals::{ActiveModal, modal_card};
use crate::workspace::CresoWorkspace;

/// Versions listed in the dialog (newest first).
const TIMELINE_LIMIT: usize = 300;
const LIST_HEIGHT: f32 = 520.0;

/// State of the open Local History dialog.
pub(crate) struct LocalHistoryModal {
    path: PathBuf,
    file_name: String,
    store: Arc<HistoryStore>,
    entries: Vec<TimelineEntry>,
    pub(crate) selected_index: usize,
    pub(crate) scroll: ScrollHandle,
    pub(crate) focus_handle: FocusHandle,
    preview: Preview,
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
            self.set_info(super::TURNED_OFF_NOTICE);
            cx.notify();
            return;
        }
        let Some(root) = self
            .explorer
            .tree
            .as_ref()
            .map(|tree| tree.root_path.clone())
        else {
            self.set_info("Open a project to use its local history.");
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
                let file_name = path
                    .file_name()
                    .map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned());
                match entries {
                    Ok(entries) if !entries.is_empty() => {
                        let focus_handle = cx.focus_handle();
                        let modal = LocalHistoryModal {
                            path,
                            file_name,
                            store,
                            entries,
                            selected_index: 0,
                            scroll: ScrollHandle::new(),
                            focus_handle: focus_handle.clone(),
                            preview: Preview::Note(u64::MAX, String::new()),
                        };
                        ws.present_modal(
                            ActiveModal::LocalHistory(Box::new(modal)),
                            Some(focus_handle),
                            window,
                            cx,
                        );
                        ws.load_local_history_preview(window, cx);
                    }
                    Ok(_) => match ws
                        .tabs
                        .document_id_for_path(&path)
                        .and_then(|id| ws.tabs.document(id))
                        .map(creso_core::Document::encoding)
                        .filter(|encoding| !encoding.is_utf8())
                    {
                        Some(encoding) => ws.set_info(format!(
                            "Local history only records UTF-8 text files. {file_name} is {encoding}, so it has no versions."
                        )),
                        None => ws.set_info(format!(
                            "No local history for {file_name} yet. Versions are recorded from now on whenever the file changes."
                        )),
                    },
                    Err(err) => ws.set_error(err.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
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
            self.set_info("Open a saved file to see its local history.");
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
                    Ok(text) if text.is_empty() => {
                        Preview::Note(version_id, String::from("Same as the current file."))
                    }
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
            "escape" => self.dismiss_modal(window, cx),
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
        let Some(entry) = modal.selected().cloned() else {
            return;
        };
        let store = Arc::clone(&modal.store);
        let path = modal.path.clone();
        let file_name = modal.file_name.clone();
        let when = entry_time(entry.at, SystemTime::now(), &TimeZone::system());
        let detail = format!(
            "{file_name} is replaced with the version from {when}. The current content stays in the local history."
        );
        let answer = window.prompt(
            PromptLevel::Warning,
            "Restore this version?",
            Some(&detail),
            &["Cancel", "Restore"],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            if !matches!(answer.await, Ok(1)) {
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
                        ws.dismiss_modal(window, cx);
                        ws.set_info(format!("Restored {file_name} to the version from {when}."));
                        ws.refresh_git_async(window, cx);
                    }
                    Err(err) => ws.set_error(format!("Could not restore {file_name}. {err}")),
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
            Preview::Loading(_) => preview_note("Loading…", cx),
            Preview::Note(_, note) => preview_note(note, cx),
        };

        let subtitle = format!(
            "{} version(s) · compared with the current file · ↑↓ select · Enter restores · Esc",
            modal.len()
        );
        modal_card(
            "local-history-card",
            1100.0,
            format!("Local History — {}", modal.file_name),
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
        .child(
            div()
                .flex()
                .flex_row()
                .justify_end()
                .gap_2()
                .p_2()
                .border_t_1()
                .border_color(theme.border)
                .child(
                    Button::new("local-history-close")
                        .small()
                        .ghost()
                        .label("Close")
                        .on_click(
                            cx.listener(|this, _, window, cx| this.dismiss_modal(window, cx)),
                        ),
                )
                .child(
                    Button::new("local-history-restore")
                        .small()
                        .primary()
                        .label("Restore This Version")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.restore_selected_local_history(window, cx);
                        })),
                ),
        )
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
