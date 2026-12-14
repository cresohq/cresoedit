//! What the user's input does to an open file: cursor moves, typing, deleting, undo, the
//! clipboard, and the toolbar toggles.

use crate::hex::{BYTES_PER_ROW, Change, HexBuffer, HexPane, Motion, moved, parse_hex_bytes};
use creso_extension_api::editors::{Changed, Effect, Input, InputParams, Modifiers};

use crate::doc::{HexDoc, changed_rows, offset_of, tool};

/// Leave space for the reply envelope, cursor, status and row changes.
const MAX_CLIPBOARD_JSON: usize = creso_extension_api::session::MAX_LINE - 4096;

/// Rows paged when the host does not say how many fit.
const DEFAULT_PAGE: u64 = 32;

/// A typed character in one of the panes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Typed {
    /// A hex digit in the hex pane (its value, 0 to 15).
    Nibble(u8),
    /// Text in the text pane, as its UTF-8 bytes.
    Bytes(Vec<u8>),
}

/// The input text produces in `pane`, or `None` when it does not edit (control characters,
/// anything but one hex digit in the hex pane).
pub(crate) fn typed(pane: HexPane, text: &str) -> Option<Typed> {
    if text.is_empty() || text.chars().any(char::is_control) {
        return None;
    }
    match pane {
        HexPane::Hex => {
            let mut chars = text.chars();
            let digit = chars.next()?.to_digit(16)?;
            if chars.next().is_some() {
                return None;
            }
            u8::try_from(digit).ok().map(Typed::Nibble)
        }
        HexPane::Text => Some(Typed::Bytes(text.as_bytes().to_vec())),
    }
}

/// The edit a hex digit makes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NibbleEdit {
    /// Overwrite the byte under the cursor with this value (first digit, low half kept).
    Overwrite(u8),
    /// Insert a byte with this value (first digit in insert mode, or at the end).
    Insert(u8),
    /// Set the byte the first digit wrote to this value (second digit).
    Amend(u8),
}

/// The edit for hex digit `value` at `offset` of a buffer of `len` bytes, where `current` is
/// the byte under the cursor (`0` at the end).
pub(crate) const fn plan_nibble(
    value: u8,
    offset: u64,
    len: u64,
    low_nibble: bool,
    insert: bool,
    current: u8,
) -> NibbleEdit {
    let value = value & 0x0F;
    if low_nibble && offset < len {
        return NibbleEdit::Amend((current & 0xF0) | value);
    }
    if insert || offset >= len {
        return NibbleEdit::Insert(value << 4);
    }
    NibbleEdit::Overwrite((value << 4) | (current & 0x0F))
}

/// The motion of a named key, or `None` for keys that do not move.
fn motion(key: &str, modifiers: Modifiers, page: u64) -> Option<Motion> {
    let jump = modifiers.control || modifiers.platform;
    Some(match key {
        "left" => Motion::Left,
        "right" => Motion::Right,
        "up" | "home" if jump => Motion::Start,
        "down" | "end" if jump => Motion::End,
        "up" => Motion::Up,
        "down" => Motion::Down,
        "pageup" => Motion::PageUp(page),
        "pagedown" => Motion::PageDown(page),
        "home" => Motion::RowStart,
        "end" => Motion::RowEnd,
        _ => return None,
    })
}

fn page_size(visible_rows: u32) -> u64 {
    match visible_rows {
        0 => DEFAULT_PAGE,
        rows => u64::from(rows).saturating_sub(1).max(1),
    }
}

impl HexDoc {
    /// Applies `params` and says what the host draws again.
    pub(crate) fn input(&mut self, params: InputParams) -> Effect {
        let before_len = self.len();
        let cursor = self.cursor;
        let was_dirty = self.buffer.is_dirty();
        let before_rows = self.marked_rows();
        let mut effect = Effect::default();
        let mut layout = false;
        let mut change = None;
        match params.input {
            Input::Key { key, modifiers } => match key.as_str() {
                "tab" => self.switch_pane(),
                "backspace" => change = self.delete(false),
                "delete" => change = self.delete(true),
                "insert" => {
                    self.insert = !self.insert;
                    layout = true;
                }
                "escape" => self.cursor.anchor = None,
                _ => {
                    if let Some(motion) = motion(&key, modifiers, page_size(params.visible_rows)) {
                        let target = moved(self.cursor.offset, motion, self.len());
                        self.cursor.move_to(target, modifiers.shift);
                    }
                }
            },
            Input::Text { text } => change = self.type_text(&text),
            Input::Click {
                cell, modifiers, ..
            } => self.click(offset_of(cell, self.len()), modifiers.shift),
            Input::Drag { cell } => {
                let (offset, _) = offset_of(cell, self.len());
                if offset != self.cursor.offset {
                    self.cursor.move_to(offset, true);
                }
            }
            Input::SelectAll => self.select_all(),
            Input::Copy => effect = self.copy(),
            Input::Cut => {
                effect = self.copy();
                if effect.clipboard.is_some() {
                    change = self.delete(true);
                }
            }
            Input::Paste { text } => change = self.paste(&text, &mut effect),
            Input::Undo => {
                let undone = self.buffer.undo();
                change = self.after_history(undone);
            }
            Input::Redo => {
                let redone = self.buffer.redo();
                change = self.after_history(redone);
            }
            Input::Command { id } => return self.command(&id),
            Input::Submit {
                id,
                text,
                backwards,
            } => {
                let message = self.submit(&id, &text, backwards);
                if id == tool::GOTO && !message.is_empty() {
                    effect.message = Some(message);
                } else {
                    effect.prompt_message = Some(message);
                }
            }
            Input::Select | Input::Pointer { .. } | Input::Answer { .. } => {}
        }
        let len = self.len();
        self.cursor.clamp(len);
        if change.is_some() {
            effect.recovery = self
                .recovery
                .then(|| crate::recovery::record(cursor, self.insert));
            self.found = None;
            self.overwrite_next = None;
            layout |= self.confirm_reload || was_dirty != self.buffer.is_dirty();
            self.confirm_reload = false;
            effect.dirty = Some(self.buffer.is_dirty());
        }
        if len == before_len {
            let after = self.marked_rows();
            let mut rows = before_rows.start.min(after.start)..before_rows.end.max(after.end);
            if let Some(change) = change {
                rows.start = rows.start.min(change.offset / BYTES_PER_ROW);
                let last = (change.offset + change.len.max(1) - 1) / BYTES_PER_ROW;
                rows.end = rows.end.max(last + 1);
            }
            effect.changed = changed_rows(rows);
        } else {
            // Bytes moved: every row from the edit on is different, and so is the size.
            effect.changed = Changed::All;
            layout = true;
        }
        if layout {
            effect.layout = Some(self.layout());
        }
        effect.selection = Some(self.selection());
        effect.status = Some(self.status());
        effect
    }

    fn click(&mut self, (offset, pane): (u64, HexPane), extend: bool) {
        if pane != self.cursor.pane {
            self.cursor.pane = pane;
            self.cursor.anchor = None;
        }
        self.cursor
            .move_to(offset, extend && pane == self.cursor.pane);
    }

    const fn switch_pane(&mut self) {
        self.cursor.pane = match self.cursor.pane {
            HexPane::Hex => HexPane::Text,
            HexPane::Text => HexPane::Hex,
        };
        self.cursor.low_nibble = false;
    }

    fn select_all(&mut self) {
        let len = self.len();
        if len > 0 {
            self.cursor.anchor = Some(0);
            self.cursor.offset = len - 1;
            self.cursor.low_nibble = false;
        }
    }

    /// Keep the edited buffer until the replacement has opened successfully.
    fn discard_and_reload(&mut self) -> Effect {
        match HexBuffer::open(self.buffer.source().path()) {
            Ok(buffer) => {
                self.replace_buffer(buffer);
                Effect {
                    recovery: self
                        .recovery
                        .then_some(creso_extension_api::editors::RecoveryAction::Reset),
                    layout: Some(self.layout()),
                    selection: Some(self.selection()),
                    changed: Changed::All,
                    dirty: Some(false),
                    message: Some("Reloaded from disk".into()),
                    ..Effect::default()
                }
            }
            Err(error) => Effect {
                message: Some(format!(
                    "Could not reload the file. Your edits are kept. {error}"
                )),
                ..Effect::default()
            },
        }
    }

    /// Toolbar changes alone leave the displayed bytes intact.
    fn command(&mut self, id: &str) -> Effect {
        match id {
            tool::DISCARD if self.confirm_reload => return self.discard_and_reload(),
            tool::RELOAD if self.buffer.is_dirty() => self.confirm_reload = true,
            tool::CANCEL => self.confirm_reload = false,
            tool::TEXT_MODE => self.search.text_mode = !self.search.text_mode,
            tool::MATCH_CASE => self.search.match_case = !self.search.match_case,
            tool::INSERT => self.insert = !self.insert,
            _ => return Effect::default(),
        }
        Effect {
            layout: Some(self.layout()),
            ..Effect::default()
        }
    }

    /// The byte at `offset`, or `0` past the end or when it cannot be read.
    fn byte_at(&self, offset: u64) -> u8 {
        let mut byte = [0];
        if offset < self.len() && self.buffer.snapshot().read(offset, &mut byte).is_ok() {
            byte[0]
        } else {
            0
        }
    }

    fn type_text(&mut self, text: &str) -> Option<Change> {
        match typed(self.cursor.pane, text)? {
            Typed::Nibble(value) => self.type_nibble(value),
            Typed::Bytes(bytes) => self.write_bytes(&bytes),
        }
    }

    fn type_nibble(&mut self, value: u8) -> Option<Change> {
        if self.cursor.anchor.take().is_some() {
            self.cursor.low_nibble = false;
        }
        let offset = self.cursor.offset;
        let plan = plan_nibble(
            value,
            offset,
            self.len(),
            self.cursor.low_nibble,
            self.insert,
            self.byte_at(offset),
        );
        let change = match plan {
            NibbleEdit::Overwrite(byte) => self.buffer.overwrite(offset, &[byte]),
            NibbleEdit::Insert(byte) => self.buffer.insert(offset, &[byte]),
            NibbleEdit::Amend(byte) => self.buffer.amend_byte(offset, byte),
        }?;
        if matches!(plan, NibbleEdit::Amend(_)) {
            self.cursor.offset = offset + 1;
            self.cursor.low_nibble = false;
        } else {
            self.cursor.low_nibble = true;
        }
        Some(change)
    }

    /// Writes `bytes` at the cursor (replacing a selection), inserting or overwriting by mode.
    fn write_bytes(&mut self, bytes: &[u8]) -> Option<Change> {
        let replaced = self.delete_selection();
        let offset = self.cursor.offset;
        let change = if self.insert || replaced.is_some() {
            self.buffer.insert(offset, bytes)
        } else {
            self.buffer.overwrite(offset, bytes)
        };
        let Some(change) = change else {
            return replaced;
        };
        self.cursor.offset = change.offset + change.len;
        self.cursor.low_nibble = false;
        Some(change)
    }

    fn delete_selection(&mut self) -> Option<Change> {
        let range = self.cursor.selection(self.len())?;
        let change = self.buffer.delete(range.start, range.end - range.start)?;
        self.cursor.anchor = None;
        self.cursor.offset = change.offset;
        self.cursor.low_nibble = false;
        Some(change)
    }

    /// Backspace deletes the selection or the byte before the cursor; Delete the selection or
    /// the byte under it.
    fn delete(&mut self, forward: bool) -> Option<Change> {
        if self.cursor.selection(self.len()).is_some() {
            return self.delete_selection();
        }
        let offset = self.cursor.offset;
        let range = if forward {
            (offset < self.len()).then(|| offset..offset + 1)
        } else {
            offset.checked_sub(1).map(|start| start..offset)
        }?;
        let change = self.buffer.delete(range.start, 1)?;
        self.cursor.anchor = None;
        self.cursor.offset = change.offset;
        self.cursor.low_nibble = false;
        Some(change)
    }

    fn after_history(&mut self, change: Option<Change>) -> Option<Change> {
        let change = change?;
        self.cursor.anchor = None;
        self.cursor.offset = change.offset;
        self.cursor.low_nibble = false;
        Some(change)
    }

    /// The selection (or the byte under the cursor) as text: `DE AD BE EF` in the hex pane,
    /// the characters in the text pane.
    fn copy(&self) -> Effect {
        let len = self.len();
        let offset = self.cursor.offset;
        let Some(range) = self
            .cursor
            .selection(len)
            .or_else(|| (offset < len).then(|| offset..offset + 1))
        else {
            return Effect::default();
        };
        let too_large = || Effect {
            message: Some("The selection is too large to copy".into()),
            ..Effect::default()
        };
        let len = range.end - range.start;
        if len > MAX_CLIPBOARD_JSON as u64
            || (self.cursor.pane == HexPane::Hex && len * 3 > MAX_CLIPBOARD_JSON as u64)
        {
            return too_large();
        }
        let mut bytes = vec![0; usize::try_from(range.end - range.start).unwrap_or(0)];
        if let Err(error) = self.buffer.snapshot().read(range.start, &mut bytes) {
            return Effect {
                message: Some(format!("Could not read the bytes: {error}")),
                ..Effect::default()
            };
        }
        let text = match self.cursor.pane {
            HexPane::Hex => bytes
                .iter()
                .map(|byte| format!("{byte:02X}"))
                .collect::<Vec<_>>()
                .join(" "),
            HexPane::Text => {
                let Ok(text) = String::from_utf8(bytes) else {
                    return Effect {
                        message: Some(
                            "Select the bytes in the hex column to copy non-UTF-8 data".into(),
                        ),
                        ..Effect::default()
                    };
                };
                if serde_json::to_vec(&text).map_or(true, |json| json.len() > MAX_CLIPBOARD_JSON) {
                    return too_large();
                }
                text
            }
        };
        Effect {
            clipboard: Some(text),
            ..Effect::default()
        }
    }

    /// Pastes hex bytes in the hex pane (`DE AD`), the text's bytes in the text pane.
    fn paste(&mut self, text: &str, effect: &mut Effect) -> Option<Change> {
        let bytes = match self.cursor.pane {
            HexPane::Hex => {
                let Some(bytes) = parse_hex_bytes(text) else {
                    effect.message = Some("The clipboard holds no hex bytes".into());
                    return None;
                };
                bytes
            }
            HexPane::Text => text.as_bytes().to_vec(),
        };
        if bytes.is_empty() {
            return None;
        }
        self.write_bytes(&bytes)
    }
}

#[cfg(test)]
mod tests {
    use crate::hex::HexPane;

    use super::{NibbleEdit, Typed, plan_nibble, typed};

    #[test]
    fn hex_digits_edit_the_hex_pane_and_characters_the_text_pane() {
        assert_eq!(typed(HexPane::Hex, "a"), Some(Typed::Nibble(10)));
        assert_eq!(typed(HexPane::Hex, "F"), Some(Typed::Nibble(15)));
        assert_eq!(typed(HexPane::Hex, "g"), None);
        assert_eq!(typed(HexPane::Hex, "ab"), None);
        assert_eq!(typed(HexPane::Text, "g"), Some(Typed::Bytes(b"g".to_vec())));
        assert_eq!(
            typed(HexPane::Text, "é"),
            Some(Typed::Bytes("é".as_bytes().to_vec()))
        );
        assert_eq!(typed(HexPane::Text, "\t"), None);
        assert_eq!(typed(HexPane::Text, ""), None);
    }

    #[test]
    fn two_digits_make_one_byte_and_keep_the_other_half() {
        assert_eq!(
            plan_nibble(0xA, 0, 4, false, false, 0x37),
            NibbleEdit::Overwrite(0xA7)
        );
        assert_eq!(
            plan_nibble(0xB, 0, 4, true, false, 0xA7),
            NibbleEdit::Amend(0xAB)
        );
        assert_eq!(
            plan_nibble(0xC, 1, 4, false, true, 0x37),
            NibbleEdit::Insert(0xC0)
        );
        assert_eq!(
            plan_nibble(0xD, 4, 4, false, false, 0),
            NibbleEdit::Insert(0xD0)
        );
    }
}
