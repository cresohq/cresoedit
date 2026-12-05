use super::CresoWorkspace;

use crate::app_state;
use creso_core::{
    DocumentId, MoveDirection, compute_minimal_edit, cut_line, duplicate_lines, move_lines,
};
use gpui_kit::component::{ActiveTheme, input::EditorState};
use gpui_kit::{ClipboardItem, Context, EntityInputHandler as _, Window};

/// Change per click of the minimap width stepper, in logical pixels.
const MINIMAP_WIDTH_STEP: f32 = 10.0;

impl CresoWorkspace {
    pub(super) fn apply_line_edit_preserving_scroll(
        editor: &mut EditorState,
        old_text: &str,
        new_text: &str,
        selection: std::ops::Range<usize>,
        reversed: bool,
        window: &mut Window,
        cx: &mut Context<'_, EditorState>,
    ) {
        if let Some(edit) = compute_minimal_edit(old_text, new_text) {
            editor.replace_text_in_range(Some(edit.utf16_range), &edit.replacement, window, cx);
        }
        editor.set_selected_range_with_direction(selection, reversed, cx);
    }

    pub(super) fn move_active_editor_lines(
        &self,
        direction: MoveDirection,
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
            let old_text = editor.value().to_string();
            let sel = editor.selected_range();
            let reversed = editor.is_selection_reversed();
            let (sel_start, sel_end) = if reversed {
                (sel.end, sel.start)
            } else {
                (sel.start, sel.end)
            };

            let Some(moved) = move_lines(&old_text, sel_start, sel_end, direction) else {
                return;
            };

            let new_reversed = moved.selection_start > moved.selection_end;
            let (lo, hi) = if new_reversed {
                (moved.selection_end, moved.selection_start)
            } else {
                (moved.selection_start, moved.selection_end)
            };
            Self::apply_line_edit_preserving_scroll(
                editor,
                &old_text,
                &moved.text,
                lo..hi,
                new_reversed,
                window,
                cx,
            );
        });
        cx.notify();
    }

    pub(super) fn duplicate_active_editor_lines(
        &self,
        direction: MoveDirection,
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
            let old_text = editor.value().to_string();
            let sel = editor.selected_range();
            let reversed = editor.is_selection_reversed();
            let (sel_start, sel_end) = if reversed {
                (sel.end, sel.start)
            } else {
                (sel.start, sel.end)
            };

            let dup = duplicate_lines(&old_text, sel_start, sel_end, direction);
            let new_reversed = dup.selection_start > dup.selection_end;
            let (lo, hi) = if new_reversed {
                (dup.selection_end, dup.selection_start)
            } else {
                (dup.selection_start, dup.selection_end)
            };
            Self::apply_line_edit_preserving_scroll(
                editor,
                &old_text,
                &dup.text,
                lo..hi,
                new_reversed,
                window,
                cx,
            );
        });
        cx.notify();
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
            let old_text = editor.value().to_string();
            let cursor = editor.selected_range().start;
            let result = cut_line(&old_text, cursor)?;
            Self::apply_line_edit_preserving_scroll(
                editor,
                &old_text,
                &result.text,
                result.cursor..result.cursor,
                false,
                window,
                cx,
            );
            Some(result.cut_text)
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
