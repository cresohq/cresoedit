use super::CresoWorkspace;

use crate::app_state;
use creso_core::sticky_scroll::{MAX_STICKY_SCROLL_LINES, MIN_STICKY_SCROLL_LINES};
use creso_core::{
    DocumentId, LineRangeEdit, MoveDirection, Rope, cut_line_in_rope, duplicate_lines_in_rope,
    move_lines_in_rope,
};
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::input::{EditorState, RopeExt as _};
use gpui_kit::{ClipboardItem, Context, EntityInputHandler as _, Window};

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
        self.set_info(format!("Language: {}", next_lang.display_name()));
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
            self.set_info(format!("Changed line endings to {label}"));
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
            "Soft wrap: On"
        } else {
            "Soft wrap: Off (exceptions still wrap)"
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
            "Show whitespace: On"
        } else {
            "Show whitespace: Off"
        });
        cx.notify();
    }

    pub(crate) fn adjust_font_size(&mut self, delta: f32, cx: &mut Context<'_, Self>) {
        let size = self.config.adjust_font_size(delta);
        self.persist_config_async(cx);
        self.set_info(format!("Font size: {size:.0} px"));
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
            "Minimap: On"
        } else {
            "Minimap: Off"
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
            "Sticky scroll: On"
        } else {
            "Sticky scroll: Off"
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
        self.set_info(format!("Sticky scroll max lines: {lines}"));
        cx.notify();
    }
}
