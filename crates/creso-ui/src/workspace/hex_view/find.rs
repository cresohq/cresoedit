//! ⌘F byte search (hex bytes or text) and ⌘G go to offset in a hex tab.

use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use creso_core::hex::{MAX_NEEDLE, SearchQuery, parse_hex_bytes, parse_offset};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{
    App, AppContext as _, Context, Entity, Focusable as _, SharedString, Subscription, Window,
};

use super::HexView;

/// An open input bar (find or go to offset).
pub(super) struct Bar {
    pub(super) input: Entity<InputState>,
    _subscription: Subscription,
}

/// Search and go-to state of a tab.
pub(super) struct FindState {
    pub(super) find: Option<Bar>,
    pub(super) goto: Option<Bar>,
    /// The query is text (UTF-8 bytes) instead of hex bytes.
    pub(super) text_mode: bool,
    pub(super) match_case: bool,
    /// The current match and the buffer revision it was found in.
    pub(super) found: Option<(Range<u64>, u64)>,
    pub(super) searching: bool,
    /// "No results", an invalid query, or an offset out of range.
    pub(super) message: Option<SharedString>,
    generation: u64,
    cancel: Arc<AtomicBool>,
}

impl Default for FindState {
    fn default() -> Self {
        Self {
            find: None,
            goto: None,
            text_mode: false,
            match_case: false,
            found: None,
            searching: false,
            message: None,
            generation: 0,
            cancel: Arc::new(AtomicBool::new(false)),
        }
    }
}

impl FindState {
    /// Drops the match highlight (the bytes changed).
    pub(super) const fn forget_match(&mut self) {
        self.found = None;
    }

    /// The match, if it still belongs to buffer `revision`.
    pub(super) fn current_match(&self, revision: u64) -> Option<Range<u64>> {
        self.found
            .as_ref()
            .filter(|(_, found_in)| *found_in == revision)
            .map(|(range, _)| range.clone())
    }

    /// Ends a running search.
    fn cancel(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
        self.cancel = Arc::new(AtomicBool::new(false));
        self.generation = self.generation.wrapping_add(1);
        self.searching = false;
    }

    /// The label next to the find field.
    pub(super) fn label(&self, revision: u64) -> SharedString {
        if self.searching {
            return "Searching…".into();
        }
        self.current_match(revision).map_or_else(
            || self.message.clone().unwrap_or_default(),
            |range| format!("At 0x{:X}", range.start).into(),
        )
    }
}

/// The bytes a find query stands for, or why it cannot be searched.
pub(super) fn query_bytes(text: &str, text_mode: bool) -> Result<Option<Vec<u8>>, &'static str> {
    if text.is_empty() {
        return Ok(None);
    }
    let bytes = if text_mode {
        text.as_bytes().to_vec()
    } else {
        parse_hex_bytes(text).ok_or("Type whole bytes, for example DE AD BE EF")?
    };
    if bytes.len() > MAX_NEEDLE {
        return Err("The query is too long");
    }
    Ok(Some(bytes))
}

impl HexView {
    /// Whether the keyboard focus is in this tab: on its bytes or in its find or go-to field.
    /// The fields sit above the byte area, outside its focus handle.
    pub(crate) fn holds_focus(&self, window: &Window, cx: &App) -> bool {
        self.focus.contains_focused(window, cx)
            || [&self.find.find, &self.find.goto]
                .into_iter()
                .flatten()
                .any(|bar| bar.input.read(cx).focus_handle(cx).is_focused(window))
    }

    pub(super) fn open_find(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.find.goto = None;
        let bar = self.find.find.take().unwrap_or_else(|| {
            let input = cx.new(|cx| InputState::new(window, cx).placeholder("Find bytes"));
            let subscription = cx.subscribe_in(
                &input,
                window,
                |this, _, event: &InputEvent, _, cx| match event {
                    InputEvent::Change => this.search(true, true, cx),
                    InputEvent::PressEnter { shift, .. } => this.search(!shift, false, cx),
                    _ => {}
                },
            );
            Bar {
                input,
                _subscription: subscription,
            }
        });
        bar.input.update(cx, |input, cx| {
            input.focus(window, cx);
            input.select_all(window, cx);
        });
        self.find.find = Some(bar);
        cx.notify();
    }

    pub(super) fn open_goto(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.close_bars();
        let input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("Go to offset: decimal, or hex like 0x1F")
        });
        let subscription = cx.subscribe_in(
            &input,
            window,
            |this, input, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { .. } => {
                    let text = input.read(cx).value().to_string();
                    this.go_to(&text, window, cx);
                }
                InputEvent::Change => {
                    this.find.message = None;
                    cx.notify();
                }
                _ => {}
            },
        );
        input.update(cx, |input, cx| input.focus(window, cx));
        self.find.goto = Some(Bar {
            input,
            _subscription: subscription,
        });
        cx.notify();
    }

    fn go_to(&mut self, text: &str, window: &mut Window, cx: &mut Context<'_, Self>) {
        let len = self
            .buffer
            .as_ref()
            .map_or(0, creso_core::hex::HexBuffer::len);
        match parse_offset(text) {
            Some(offset) if offset <= len => {
                self.close_bars();
                self.set_cursor(offset, false, cx);
                self.focus.focus(window, cx);
            }
            Some(_) => {
                self.find.message = Some(format!("The file has {len} bytes (0x{len:X})").into());
            }
            None => {
                self.find.message = Some("Type a decimal offset, or hex like 0x1F".into());
            }
        }
        cx.notify();
    }

    pub(super) fn close_bars(&mut self) {
        self.find.cancel();
        self.find.find = None;
        self.find.goto = None;
        self.find.message = None;
    }

    pub(super) fn close_find(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.close_bars();
        self.find.forget_match();
        self.focus.focus(window, cx);
        cx.notify();
    }

    pub(super) fn toggle_text_mode(&mut self, cx: &mut Context<'_, Self>) {
        self.find.text_mode = !self.find.text_mode;
        self.search(true, true, cx);
    }

    pub(super) fn toggle_match_case(&mut self, cx: &mut Context<'_, Self>) {
        self.find.match_case = !self.find.match_case;
        self.search(true, true, cx);
    }

    /// Searches from the current match (or the cursor) in the background. While typing the
    /// query (`include_from`), a match at the current position counts.
    pub(super) fn search(&mut self, forward: bool, include_from: bool, cx: &mut Context<'_, Self>) {
        self.find.cancel();
        self.find.message = None;
        let text = self
            .find
            .find
            .as_ref()
            .map_or_else(String::new, |bar| bar.input.read(cx).value().to_string());
        let needle = match query_bytes(&text, self.find.text_mode) {
            Ok(Some(needle)) => needle,
            Ok(None) => {
                self.find.forget_match();
                cx.notify();
                return;
            }
            Err(message) => {
                self.find.forget_match();
                self.find.message = Some(message.into());
                cx.notify();
                return;
            }
        };
        let Some(buffer) = self.buffer.as_ref() else {
            return;
        };
        let revision = buffer.revision();
        let from = self
            .find
            .current_match(revision)
            .map_or(self.cursor.offset, |range| range.start);
        let query = SearchQuery {
            needle,
            ignore_ascii_case: self.find.text_mode && !self.find.match_case,
        };
        let snapshot = buffer.snapshot();
        let cancel = self.find.cancel.clone();
        let generation = self.find.generation;
        self.find.searching = true;
        cx.spawn(async move |this, cx| {
            let width = query.needle.len() as u64;
            let result = cx
                .background_executor()
                .spawn(async move {
                    creso_core::hex::find(&snapshot, &query, from, forward, include_from, &cancel)
                })
                .await;
            let _ = this.update(cx, |view, cx| {
                if view.find.generation != generation {
                    return;
                }
                view.find.searching = false;
                match result {
                    Ok(Some(start)) => view.show_match(start..start + width, revision),
                    Ok(None) => {
                        view.find.forget_match();
                        view.find.message = Some("No results".into());
                    }
                    Err(error) => view.find.message = Some(error.to_string().into()),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Selects a match and scrolls to it.
    fn show_match(&mut self, range: Range<u64>, revision: u64) {
        let current = self
            .buffer
            .as_ref()
            .map(creso_core::hex::HexBuffer::revision);
        if current != Some(revision) {
            return;
        }
        self.cursor.anchor = Some(range.start);
        self.cursor.offset = range.end.saturating_sub(1).max(range.start);
        self.cursor.low_nibble = false;
        self.find.found = Some((range, revision));
        self.reveal_cursor();
    }
}

#[cfg(test)]
mod tests {
    use super::query_bytes;

    #[test]
    fn queries_are_hex_bytes_or_text() {
        assert_eq!(query_bytes("", false), Ok(None));
        assert_eq!(query_bytes("de ad", false), Ok(Some(vec![0xDE, 0xAD])));
        assert!(query_bytes("dea", false).is_err());
        assert_eq!(query_bytes("dea", true), Ok(Some(b"dea".to_vec())));
        assert!(query_bytes(&"a".repeat(2000), true).is_err());
    }
}
