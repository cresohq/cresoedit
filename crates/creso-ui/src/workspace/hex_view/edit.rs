//! Cursor motions and byte edits of a hex tab.

use creso_core::hex::{BYTES_PER_ROW, Change, HexPane, Motion, moved};
use gpui_kit::{Context, KeyDownEvent, Window};

use super::typing::{NibbleEdit, Typed, plan_nibble, typed};
use super::{EditMode, HexView, Phase, geometry};

impl HexView {
    fn len(&self) -> u64 {
        self.buffer
            .as_ref()
            .map_or(0, creso_core::hex::HexBuffer::len)
    }

    /// Whether edits are possible right now (open and not saving).
    fn editable(&self) -> bool {
        self.phase == Phase::Open && !self.saving && self.buffer.is_some()
    }

    /// Moves the cursor; with `extend`, the selection grows.
    pub(super) fn move_cursor(&mut self, motion: Motion, extend: bool, cx: &mut Context<'_, Self>) {
        let motion = match motion {
            Motion::PageUp(_) => Motion::PageUp(self.visible_rows().saturating_sub(1).max(1)),
            Motion::PageDown(_) => Motion::PageDown(self.visible_rows().saturating_sub(1).max(1)),
            other => other,
        };
        let target = moved(self.cursor.offset, motion, self.len());
        self.set_cursor(target, extend, cx);
    }

    /// Puts the cursor on `offset` and scrolls it into view.
    pub(super) fn set_cursor(&mut self, offset: u64, extend: bool, cx: &mut Context<'_, Self>) {
        self.cursor.move_to(offset.min(self.len()), extend);
        self.reveal_cursor();
        cx.notify();
    }

    /// Scrolls so the cursor's row is on screen.
    pub(super) fn reveal_cursor(&mut self) {
        let row = self.cursor.offset / BYTES_PER_ROW;
        self.top_row = geometry::revealed(self.top_row, row, self.visible_rows());
        self.scroll_remainder = 0.0;
    }

    pub(super) fn select_all(&mut self, cx: &mut Context<'_, Self>) {
        let len = self.len();
        if len == 0 {
            return;
        }
        self.cursor.anchor = Some(0);
        self.cursor.offset = len - 1;
        self.cursor.low_nibble = false;
        cx.notify();
    }

    pub(super) fn switch_pane(&mut self, cx: &mut Context<'_, Self>) {
        self.cursor.pane = match self.cursor.pane {
            HexPane::Hex => HexPane::Text,
            HexPane::Text => HexPane::Hex,
        };
        self.cursor.low_nibble = false;
        cx.notify();
    }

    pub(super) fn toggle_insert(&mut self, cx: &mut Context<'_, Self>) {
        self.mode = match self.mode {
            EditMode::Overwrite => EditMode::Insert,
            EditMode::Insert => EditMode::Overwrite,
        };
        cx.notify();
    }

    /// Typing: hex digits in the hex pane, characters in the text pane.
    pub(super) fn on_key_down(
        &mut self,
        event: &KeyDownEvent,
        _window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let modifiers = event.keystroke.modifiers;
        if modifiers.control || modifiers.platform || modifiers.function {
            return;
        }
        let Some(key_char) = event.keystroke.key_char.as_deref() else {
            return;
        };
        let Some(input) = typed(self.cursor.pane, key_char) else {
            return;
        };
        cx.stop_propagation();
        if !self.editable() {
            return;
        }
        match input {
            Typed::Nibble(value) => self.type_nibble(value, cx),
            Typed::Bytes(bytes) => self.type_bytes(&bytes, cx),
        }
    }

    fn type_nibble(&mut self, value: u8, cx: &mut Context<'_, Self>) {
        self.collapse_selection();
        let offset = self.cursor.offset;
        let len = self.len();
        let current = if offset < len {
            self.byte_at(offset, cx)
        } else {
            None
        };
        let plan = plan_nibble(
            value,
            offset,
            len,
            self.cursor.low_nibble,
            self.mode == EditMode::Insert,
            current,
        );
        let Some(buffer) = self.buffer.as_mut() else {
            return;
        };
        let change = match plan {
            NibbleEdit::Overwrite(byte) => buffer.overwrite(offset, &[byte]),
            NibbleEdit::Insert(byte) => buffer.insert(offset, &[byte]),
            NibbleEdit::Amend(byte) => buffer.amend_byte(offset, byte),
            NibbleEdit::NeedByte => return,
        };
        if change.is_none() {
            return;
        }
        if matches!(plan, NibbleEdit::Amend(_)) {
            self.cursor.offset = offset + 1;
            self.cursor.low_nibble = false;
        } else {
            self.cursor.low_nibble = true;
        }
        self.after_edit(cx);
    }

    fn type_bytes(&mut self, bytes: &[u8], cx: &mut Context<'_, Self>) {
        self.collapse_selection();
        let offset = self.cursor.offset;
        let insert = self.mode == EditMode::Insert;
        let Some(buffer) = self.buffer.as_mut() else {
            return;
        };
        let change = if insert {
            buffer.insert(offset, bytes)
        } else {
            buffer.overwrite(offset, bytes)
        };
        if let Some(change) = change {
            self.cursor.offset = change.offset + change.len;
            self.cursor.low_nibble = false;
            self.after_edit(cx);
        }
    }

    /// Backspace deletes the selection or the byte before the cursor; Delete the selection or
    /// the byte under it.
    pub(super) fn delete(&mut self, forward: bool, cx: &mut Context<'_, Self>) {
        if !self.editable() {
            return;
        }
        let len = self.len();
        let range = self.cursor.selection(len).or_else(|| {
            let offset = self.cursor.offset;
            if forward {
                (offset < len).then(|| offset..offset + 1)
            } else {
                offset.checked_sub(1).map(|start| start..offset)
            }
        });
        let Some(range) = range else {
            return;
        };
        let Some(buffer) = self.buffer.as_mut() else {
            return;
        };
        if let Some(change) = buffer.delete(range.start, range.end - range.start) {
            self.cursor.anchor = None;
            self.cursor.offset = change.offset;
            self.cursor.low_nibble = false;
            self.after_edit(cx);
        }
    }

    pub(super) fn undo(&mut self, cx: &mut Context<'_, Self>) {
        if !self.editable() {
            return;
        }
        let change = self
            .buffer
            .as_mut()
            .and_then(creso_core::hex::HexBuffer::undo);
        self.after_history(change, cx);
    }

    pub(super) fn redo(&mut self, cx: &mut Context<'_, Self>) {
        if !self.editable() {
            return;
        }
        let change = self
            .buffer
            .as_mut()
            .and_then(creso_core::hex::HexBuffer::redo);
        self.after_history(change, cx);
    }

    fn after_history(&mut self, change: Option<Change>, cx: &mut Context<'_, Self>) {
        let Some(change) = change else {
            return;
        };
        self.cursor.anchor = None;
        self.cursor.offset = change.offset;
        self.cursor.low_nibble = false;
        self.after_edit(cx);
    }

    const fn collapse_selection(&mut self) {
        if self.cursor.anchor.take().is_some() {
            self.cursor.low_nibble = false;
        }
    }

    /// After any change of the bytes: keep the cursor inside, show it, report dirtiness.
    fn after_edit(&mut self, cx: &mut Context<'_, Self>) {
        let len = self.len();
        self.cursor.clamp(len);
        self.find.forget_match();
        self.reveal_cursor();
        self.emit_dirty(cx);
        cx.notify();
    }
}
