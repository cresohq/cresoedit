use std::path::{Path, PathBuf};

use super::CresoWorkspace;
use super::encoding_menu::{ReopenWithEncoding, SaveWithEncoding, encoding_menu};

use crate::app_state;
use creso_core::sticky_scroll::{MAX_STICKY_SCROLL_LINES, MIN_STICKY_SCROLL_LINES};
use creso_core::{
    CoreError, Document, DocumentId, LineRangeEdit, MoveDirection, OpenEncoding, Rope,
    TextEncoding, cut_line_in_rope, duplicate_lines_in_rope, move_lines_in_rope,
};
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::input::{EditorState, RopeExt as _};
use gpui_kit::{ClipboardItem, Context, EntityInputHandler as _, Pixels, Point, Window};

/// Change per click of the minimap width stepper, in logical pixels.
const MINIMAP_WIDTH_STEP: f32 = 10.0;

impl CresoWorkspace {
    /// Applies a line command's edit as one undo step and restores its selection.
    ///
    /// Only the touched lines are replaced, so the scroll position stays where it was.
    pub(super) fn apply_line_range_edit(
        editor: &mut EditorState,
        edit: &LineRangeEdit,
        window: &mut Window,
        cx: &mut Context<'_, EditorState>,
    ) {
        if !edit.is_noop() {
            let text = editor.text();
            let range_utf16 = text.offset_to_offset_utf16(edit.byte_range.start)
                ..text.offset_to_offset_utf16(edit.byte_range.end);
            editor.replace_text_in_range(Some(range_utf16), &edit.replacement, window, cx);
        }
        let reversed = edit.selection_start > edit.selection_end;
        let range = if reversed {
            edit.selection_end..edit.selection_start
        } else {
            edit.selection_start..edit.selection_end
        };
        editor.set_selected_range_with_direction(range, reversed, cx);
    }

    /// Runs a line command on the focused editor's selection (anchor, head) and applies its edit.
    pub(super) fn run_line_command(
        &self,
        command: impl FnOnce(&Rope, usize, usize) -> Option<LineRangeEdit>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(doc_id) = self.active_focused_doc_id() else {
            return;
        };
        let Some(slot) = self.editors.get(&doc_id) else {
            return;
        };

        slot.state.update(cx, |editor, cx| {
            let sel = editor.selected_range();
            let (anchor, head) = if editor.is_selection_reversed() {
                (sel.end, sel.start)
            } else {
                (sel.start, sel.end)
            };
            if let Some(edit) = command(editor.text(), anchor, head) {
                Self::apply_line_range_edit(editor, &edit, window, cx);
            }
        });
        // No workspace notify: the editor redraws its pane, and the change sync notifies the
        // workspace when what it shows changes (the unsaved marker).
    }

    pub(super) fn move_active_editor_lines(
        &self,
        direction: MoveDirection,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.run_line_command(
            |text, anchor, head| move_lines_in_rope(text, anchor, head, direction),
            window,
            cx,
        );
    }

    pub(super) fn duplicate_active_editor_lines(
        &self,
        direction: MoveDirection,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.run_line_command(
            |text, anchor, head| duplicate_lines_in_rope(text, anchor, head, direction),
            window,
            cx,
        );
    }

    /// Intercepts `Cut` (`Cmd+X` / Edit → Cut) during the capture phase on code editors.
    ///
    /// When text is selected, propagates normally to `gpui-kit`'s built-in selection cut.
    /// When nothing is selected, cuts the entire active line onto the clipboard and stops
    /// propagation so `InputState::cut` does not overwrite the clipboard with an empty string.
    pub(crate) fn capture_editor_cut(
        &self,
        doc_id: DocumentId,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(slot) = self.editors.get(&doc_id) else {
            cx.propagate();
            return;
        };
        if !slot.state.read(cx).selected_range().is_empty() {
            cx.propagate();
            return;
        }

        let cut_text = slot.state.update(cx, |editor, cx| {
            let cursor = editor.selected_range().start;
            let (edit, cut_text) = cut_line_in_rope(editor.text(), cursor)?;
            Self::apply_line_range_edit(editor, &edit, window, cx);
            Some(cut_text)
        });
        if let Some(copied) = cut_text {
            cx.write_to_clipboard(ClipboardItem::new_string(copied));
            cx.notify();
        }
    }

    // --- Document & Editor management ---

    pub(super) fn cycle_active_language(&mut self, cx: &mut Context<'_, Self>) {
        let Some((doc_id, next_lang)) = self.active_focused_document().and_then(|doc| {
            if (doc.is_image() && !doc.is_svg()) || self.markdown_previews.contains_key(&doc.id()) {
                None
            } else {
                Some((doc.id(), doc.language().next()))
            }
        }) else {
            return;
        };

        if let Some(doc) = self.tabs.document_mut(doc_id) {
            doc.set_language(next_lang);
        }
        if let Some(slot) = self.editors.get(&doc_id) {
            slot.state.update(cx, |ed, cx| {
                ed.set_highlighter(self.editor_syntax_key(next_lang), cx);
            });
        }
        self.sync_bracket_colors(doc_id, cx);
        // Extension tools match by language too.
        crate::language_tools::path_changed(self, doc_id, cx);
        self.set_info(tr!(
            "workspace.editor_commands.language",
            next_lang = next_lang.display_name()
        ));
        cx.notify();
    }

    pub(super) fn toggle_active_line_ending(
        &mut self,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(doc_id) = self.active_focused_doc_id() else {
            return;
        };
        if self.markdown_previews.contains_key(&doc_id)
            || self
                .tabs
                .document(doc_id)
                .is_some_and(|doc| doc.is_image() && !doc.is_svg())
        {
            return;
        }
        if let Some(doc) = self.tabs.document_mut(doc_id) {
            doc.toggle_line_ending();
            let label = doc.line_ending().label();
            self.pin_edited_preview(doc_id, cx);
            self.autosave_or_back_up(doc_id, window, cx);
            self.set_info(tr!(
                "workspace.editor_commands.changed_line_endings_to",
                label
            ));
            self.update_window_title(window, cx);
            cx.notify();
        }
    }

    pub(crate) fn toggle_soft_wrap(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.config.soft_wrap = !self.config.soft_wrap;
        let wrap = self.config.soft_wrap;
        self.sync_all_editor_soft_wrap(window, cx);
        self.persist_config_async(cx);
        self.set_info(if wrap {
            tr!("workspace.editor_commands.soft_wrap_on")
        } else {
            tr!("workspace.editor_commands.soft_wrap_off_exceptions_still_wrap")
        });
        cx.notify();
    }

    pub(crate) fn toggle_show_whitespace(
        &mut self,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.config.show_whitespace = !self.config.show_whitespace;
        self.sync_all_editor_show_whitespace(window, cx);
        self.persist_config_async(cx);
        self.set_info(if self.config.show_whitespace {
            tr!("workspace.editor_commands.show_whitespace_on")
        } else {
            tr!("workspace.editor_commands.show_whitespace_off")
        });
        cx.notify();
    }

    /// Turns wrapping the selection in typed quotes and brackets on or off in every editor.
    pub(crate) fn toggle_surround_selection(&mut self, _: &mut Window, cx: &mut Context<'_, Self>) {
        self.config.surround_selection = !self.config.surround_selection;
        self.sync_all_editor_surround_selection(cx);
        self.persist_config_async(cx);
        self.set_info(if self.config.surround_selection {
            tr!("workspace.editor_commands.surround_selection_on")
        } else {
            tr!("workspace.editor_commands.surround_selection_off")
        });
        cx.notify();
    }

    /// Applies the surround-selection setting to every open editor. Nothing is redrawn.
    pub(super) fn sync_all_editor_surround_selection(&self, cx: &mut Context<'_, Self>) {
        let enabled = self.config.surround_selection;
        for slot in self.editors.values() {
            if slot.state.read(cx).surround_selection_enabled() != enabled {
                slot.state
                    .update(cx, |editor, _| editor.set_surround_selection(enabled));
            }
        }
    }

    pub(crate) fn adjust_font_size(&mut self, delta: f32, cx: &mut Context<'_, Self>) {
        let size = self.config.adjust_font_size(delta);
        self.persist_config_async(cx);
        self.set_info(tr!(
            "workspace.editor_commands.font_size_px",
            size = format_args!("{size:.0}")
        ));
        cx.notify();
    }

    pub(super) fn toggle_theme(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.cancel_theme_preview(window, cx);
        let (id, fallback) = if cx.theme().is_dark() {
            (
                &self.config.last_light_theme,
                creso_core::theme::LIGHT_DEFAULT,
            )
        } else {
            (
                &self.config.last_dark_theme,
                creso_core::theme::DARK_DEFAULT,
            )
        };
        let id = app_state::themes(cx)
            .get(id)
            .filter(|s| s.config.mode.is_dark() != cx.theme().is_dark())
            .map_or(fallback, |_| id)
            .to_owned();
        self.commit_theme(id, window, cx);
    }

    // --- Action handlers ---

    /// Shows or hides the minimap in every editor. Hiding it drops the pictures and stops all
    /// minimap work.
    pub(crate) fn toggle_minimap(&mut self, cx: &mut Context<'_, Self>) {
        self.config.minimap = !self.config.minimap;
        self.release_minimaps_when_off(cx);
        self.persist_config_async(cx);
        self.set_info(if self.config.minimap {
            tr!("workspace.editor_commands.minimap_on")
        } else {
            tr!("workspace.editor_commands.minimap_off")
        });
        cx.notify();
    }

    /// Drops every minimap picture and stops their work once the minimap is off.
    pub(super) fn release_minimaps_when_off(&self, cx: &mut Context<'_, Self>) {
        if self.config.minimap {
            return;
        }
        for slot in self.editors.values() {
            slot.minimap.release();
        }
        cx.defer(crate::minimap::drop_retired_images);
    }

    pub(crate) fn step_minimap_width(&mut self, grow: bool, cx: &mut Context<'_, Self>) {
        let delta = if grow {
            MINIMAP_WIDTH_STEP
        } else {
            -MINIMAP_WIDTH_STEP
        };
        self.config
            .set_minimap_width(self.config.minimap_width + delta);
        self.persist_config_async(cx);
        cx.notify();
    }
}

/// Sticky scroll settings: attach or remove the pinned-scope provider on open editors.
impl CresoWorkspace {
    /// Gives the editor of `doc_id` sticky scroll when the setting is on and the file is not over
    /// the large-file limits; removes it otherwise.
    pub(super) fn apply_sticky_scroll(&self, doc_id: DocumentId, cx: &mut Context<'_, Self>) {
        let Some(slot) = self.editors.get(&doc_id) else {
            return;
        };
        let enabled = self.config.sticky_scroll
            && self
                .tabs
                .document(doc_id)
                .is_some_and(|doc| !doc.exceeds_syntax_highlight_limits());
        let wanted = enabled.then_some(self.config.sticky_scroll_max_lines);
        let current = slot
            .state
            .read(cx)
            .sticky_scroll()
            .map(gpui_kit::base::input::StickyScroll::max_lines);
        if current != wanted {
            slot.state.update(cx, |editor, cx| {
                editor.set_sticky_scroll(wanted.map(crate::sticky_scroll::sticky_scroll), cx);
            });
        }
    }

    pub(super) fn sync_all_editor_sticky_scroll(&self, cx: &mut Context<'_, Self>) {
        let doc_ids: Vec<DocumentId> = self.editors.keys().copied().collect();
        for doc_id in doc_ids {
            self.apply_sticky_scroll(doc_id, cx);
        }
    }

    pub(crate) fn toggle_sticky_scroll(&mut self, _: &mut Window, cx: &mut Context<'_, Self>) {
        self.config.sticky_scroll = !self.config.sticky_scroll;
        self.sync_all_editor_sticky_scroll(cx);
        self.persist_config_async(cx);
        self.set_info(if self.config.sticky_scroll {
            tr!("workspace.editor_commands.sticky_scroll_on")
        } else {
            tr!("workspace.editor_commands.sticky_scroll_off")
        });
        cx.notify();
    }

    pub(crate) fn adjust_sticky_scroll_max_lines(
        &mut self,
        delta: isize,
        cx: &mut Context<'_, Self>,
    ) {
        let lines = self
            .config
            .sticky_scroll_max_lines
            .saturating_add_signed(delta)
            .clamp(MIN_STICKY_SCROLL_LINES, MAX_STICKY_SCROLL_LINES);
        if lines == self.config.sticky_scroll_max_lines {
            return;
        }
        self.config.sticky_scroll_max_lines = lines;
        self.sync_all_editor_sticky_scroll(cx);
        self.persist_config_async(cx);
        self.set_info(tr!(
            "workspace.editor_commands.sticky_scroll_max_lines",
            lines
        ));
        cx.notify();
    }

    /// Opens the menu of the status bar's encoding item for the active text tab.
    pub(super) fn open_encoding_menu(
        &self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(doc) = self
            .active_focused_document()
            .filter(|doc| doc.can_edit_text())
        else {
            return;
        };
        encoding_menu(doc.id(), doc.encoding(), doc.path().is_some()).show(position, window, cx);
    }

    pub(super) fn on_reopen_with_encoding(
        &mut self,
        action: &ReopenWithEncoding,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let ReopenWithEncoding { doc_id, encoding } = *action;
        if self.saves.running.contains(&doc_id) {
            self.set_error(tr!("workspace.shared.wait_for_the_current_save_to"));
            cx.notify();
            return;
        }
        self.sync_editor_to_document(doc_id, cx);
        let Some(doc) = self.tabs.document(doc_id) else {
            return;
        };
        let Some(path) = doc.path().map(Path::to_path_buf) else {
            return;
        };
        let answer = doc.is_dirty().then(|| {
            let title = tr!(
                "workspace.editor_commands.reopen_with",
                doc = doc.display_name(),
                encoding
            );
            crate::modals::ConfirmDialog::new("reopen-encoding", title)
                .detail(tr!(
                    "workspace.editor_commands.the_unsaved_changes_in_this_tab"
                ))
                .secondary(tr!("common.cancel"))
                .danger(tr!("workspace.editor_commands.reopen"))
                .open(window, cx)
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Some(answer) = answer
                && answer.await != Some(1)
            {
                return;
            }
            let read_path = path.clone();
            let loaded = cx
                .background_executor()
                .spawn(async move {
                    Document::from_file_with(doc_id, read_path, OpenEncoding::Exact(encoding))
                })
                .await;
            let _ = this.update_in(cx, |ws, window, cx| {
                ws.apply_reopened_document(doc_id, &path, encoding, loaded, window, cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn apply_reopened_document(
        &mut self,
        doc_id: DocumentId,
        path: &Path,
        encoding: TextEncoding,
        loaded: Result<Document, CoreError>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(current) = self.tabs.document_mut(doc_id) else {
            return;
        };
        if current.path() != Some(path) {
            return;
        }
        let name = current.display_name();
        match loaded {
            Ok(mut reopened) => {
                reopened.set_language(current.language());
                // Says "with BOM" or not as the file has it, whichever UTF-8 or UTF-16 was chosen.
                let actual = reopened.encoding();
                let text_changed = current.rope() != reopened.rope();
                *current = reopened;
                self.git.worktree.stale_docs.remove(doc_id);
                if text_changed {
                    // Also refreshes the gutter marks.
                    self.show_document_text_from_disk(doc_id, window, cx);
                } else {
                    self.refresh_editor_gutter_async(doc_id, window, cx);
                }
                self.note_unsaved_change(doc_id, cx);
                self.update_window_title(window, cx);
                self.set_info(tr!("workspace.editor_commands.reopened_as", name, actual));
            }
            Err(err) => self.set_error(tr!(
                "workspace.editor_commands.could_not_reopen_as",
                name,
                encoding,
                err
            )),
        }
    }

    pub(super) fn on_save_with_encoding(
        &mut self,
        action: &SaveWithEncoding,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let SaveWithEncoding { doc_id, encoding } = *action;
        let plain_text = self
            .tabs
            .document(doc_id)
            .is_some_and(Document::can_edit_text)
            && !self.extensions.has_document(doc_id)
            && !self.markdown_previews.contains_key(&doc_id);
        if !plain_text {
            self.set_error(tr!("workspace.editor_commands.this_tab_cannot_be_saved_in"));
            cx.notify();
            return;
        }
        self.sync_editor_to_document(doc_id, cx);
        self.saves.read_only.retry(doc_id);
        let path = self
            .tabs
            .document(doc_id)
            .and_then(Document::path)
            .map(PathBuf::from);
        if let Some(path) = path {
            self.persist_document_in(doc_id, path, false, Some(encoding), window, cx);
            return;
        }
        // An untitled tab has nothing on disk yet: its first save uses the encoding.
        if let Some(doc) = self.tabs.document_mut(doc_id) {
            doc.set_encoding(encoding);
        }
        self.prompt_save_as(doc_id, false, window, cx);
        cx.notify();
    }
}
