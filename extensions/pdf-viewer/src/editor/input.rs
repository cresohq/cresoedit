//! Input from the host: pointer presses and drags on pages, keys, clipboard, undo and prompts.

use creso_extension_api::editors::{
    CanvasPoint, Effect, Input, InputParams, MAX_CLIPBOARD, Modifiers, PointerAction,
};

use super::PdfEditor;
use super::tools::{id, message};
use crate::edits::Edit;
use crate::selection::{Selection, TextPoint, hit_caret, selected_text, word_at};

impl PdfEditor {
    /// Answers one input.
    pub fn input(&mut self, params: InputParams) -> Effect {
        if let Some(page) = params.view_page.and_then(|page| usize::try_from(page).ok()) {
            self.view_page = page.min(self.edits.pages().len().saturating_sub(1));
        }
        match params.input {
            Input::Pointer {
                action,
                point,
                count,
                modifiers,
            } => self.pointer(action, point, count, modifiers),
            Input::Key { key, .. } => self.key(&key),
            Input::Command { id } => self.command(&id),
            Input::Submit {
                id,
                text,
                backwards,
            } => match id.as_str() {
                id::FIND => self.find(&text, backwards),
                id::GOTO => self.go_to(&text),
                _ => Effect::default(),
            },
            Input::Copy => self.copy(),
            Input::SelectAll => self.select_all(),
            Input::Undo => self.edit(&Edit::Undo),
            Input::Redo => self.edit(&Edit::Redo),
            _ => Effect::default(),
        }
    }

    fn key(&mut self, key: &str) -> Effect {
        match key {
            "escape" => {
                self.selection = None;
                self.selected_highlight = None;
                self.selected_pages.clear();
                self.clear_search();
                self.refresh()
            }
            "delete" | "backspace" if self.selected_highlight.is_some() => self.remove_highlight(),
            "delete" | "backspace" if !self.selected_pages.is_empty() => self.command(id::DELETE),
            _ => Effect::default(),
        }
    }

    fn pointer(
        &mut self,
        action: PointerAction,
        point: CanvasPoint,
        count: u8,
        modifiers: Modifiers,
    ) -> Effect {
        let Ok(index) = usize::try_from(point.page) else {
            return Effect::default();
        };
        match action {
            PointerAction::Down => self.press(index, (point.x, point.y), count, modifiers),
            PointerAction::Drag if self.dragging => self.drag(index, (point.x, point.y)),
            PointerAction::Drag => Effect::default(),
            PointerAction::Up => {
                self.dragging = false;
                Effect::default()
            }
        }
    }

    /// The caret under a canvas point of display page `index`.
    fn caret_at(&mut self, index: usize, point: (f32, f32)) -> Option<(usize, usize)> {
        let source = self.edits.pages().get(index)?.source;
        let at = self.source_point(index, point)?;
        let chars = self.text_of(source).ok()?;
        Some((hit_caret(&chars, at)?, chars.len()))
    }

    fn press(
        &mut self,
        index: usize,
        point: (f32, f32),
        count: u8,
        modifiers: Modifiers,
    ) -> Effect {
        if index >= self.edits.pages().len() {
            return Effect::default();
        }
        if modifiers.platform || modifiers.control {
            // ⌘-click (Ctrl-click) picks pages for the page tools.
            if !self.selected_pages.remove(&index) {
                self.selected_pages.insert(index);
            }
            self.selection = None;
            self.selected_highlight = None;
            return self.refresh();
        }
        if !modifiers.shift {
            self.selected_pages.clear();
        }
        self.selected_highlight = self.highlight_at(index, point);
        if self.selected_highlight.is_some() {
            self.selection = None;
            return self.refresh();
        }
        let Some((caret, len)) = self.caret_at(index, point) else {
            self.selection = None;
            return self.refresh();
        };
        let here = TextPoint { page: index, caret };
        self.selection = Some(if count >= 2 {
            let source = self.edits.pages().get(index).map(|entry| entry.source);
            let word = source
                .and_then(|source| self.text_of(source).ok())
                .map_or_else(|| caret..caret.min(len), |chars| word_at(&chars, caret));
            Selection {
                anchor: TextPoint {
                    page: index,
                    caret: word.start,
                },
                head: TextPoint {
                    page: index,
                    caret: word.end,
                },
            }
        } else if modifiers.shift {
            Selection {
                anchor: self.selection.map_or(here, |selection| selection.anchor),
                head: here,
            }
        } else {
            Selection::caret(here)
        });
        self.dragging = count < 2;
        self.refresh()
    }

    /// The page a drag point beyond the pressed page's top or bottom edge is over. CresoEdit
    /// keeps drag points relative to the pressed page; the pages below and above follow at about
    /// their own heights (the gaps between pages are a few pixels on screen).
    fn page_under(&self, mut index: usize, (x, mut y): (f32, f32)) -> (usize, (f32, f32)) {
        let height = |index: usize| self.page_region(index).map_or(0.0, |region| region.height);
        while y > height(index) && index + 1 < self.edits.pages().len() {
            y -= height(index);
            index += 1;
        }
        while y < 0.0 && index > 0 {
            index -= 1;
            y += height(index);
        }
        (index, (x, y))
    }

    fn drag(&mut self, index: usize, point: (f32, f32)) -> Effect {
        let (index, point) = self.page_under(index, point);
        let Some((caret, _)) = self.caret_at(index, point) else {
            return Effect::default();
        };
        let head = TextPoint { page: index, caret };
        match self.selection.as_mut() {
            Some(selection) if selection.head != head => {
                let was_empty = selection.is_empty();
                selection.head = head;
                let mut effect = self.refresh();
                if was_empty == self.selection.is_some_and(|selection| selection.is_empty()) {
                    // The Highlight button only changes when the selection starts or ends.
                    effect.layout = None;
                }
                effect
            }
            _ => Effect::default(),
        }
    }

    /// The new highlight under a point of display page `index`, if any.
    fn highlight_at(&self, index: usize, point: (f32, f32)) -> Option<u64> {
        let source = self.edits.pages().get(index)?.source;
        let (x, y) = self.source_point(index, point)?;
        self.edits
            .highlights_on(source)
            .find(|highlight| {
                highlight
                    .quads
                    .iter()
                    .any(|[x0, y0, x1, y1]| x >= *x0 && x <= *x1 && y >= *y0 && y <= *y1)
            })
            .map(|highlight| highlight.id)
    }

    fn select_all(&mut self) -> Effect {
        let Some(last) = self.edits.pages().len().checked_sub(1) else {
            return Effect::default();
        };
        let source = self.edits.pages().get(last).map(|entry| entry.source);
        let len = source
            .and_then(|source| self.text_of(source).ok())
            .map_or(0, |chars| chars.len());
        self.selected_highlight = None;
        self.selection = Some(Selection {
            anchor: TextPoint { page: 0, caret: 0 },
            head: TextPoint {
                page: last,
                caret: len,
            },
        });
        self.refresh()
    }

    /// The selected text for the clipboard, at most [`MAX_CLIPBOARD`] bytes.
    fn copy(&mut self) -> Effect {
        let Some(selection) = self.selection.filter(|selection| !selection.is_empty()) else {
            return Effect::default();
        };
        let (start, end) = selection.ordered();
        let mut ranges = Vec::new();
        let mut size = 0_usize;
        for page in start.page..=end.page {
            let Some(source) = self.edits.pages().get(page).map(|entry| entry.source) else {
                continue;
            };
            let chars = match self.text_of(source) {
                Ok(chars) => chars,
                Err(error) => return message(&error),
            };
            size = size.saturating_add(chars.len() * 4);
            ranges.push((page, chars));
            if size > MAX_CLIPBOARD {
                break;
            }
        }
        let page_ranges = selection.page_ranges(|page| {
            ranges
                .iter()
                .find(|(index, _)| *index == page)
                .map(|(_, chars)| chars.len())
        });
        let mut text = selected_text(&page_ranges, |page| {
            ranges
                .iter()
                .find(|(index, _)| *index == page)
                .map(|(_, chars)| chars.as_slice())
        });
        if text.len() > MAX_CLIPBOARD {
            let mut cut = MAX_CLIPBOARD;
            while !text.is_char_boundary(cut) {
                cut -= 1;
            }
            text.truncate(cut);
        }
        Effect {
            clipboard: Some(text),
            ..Effect::default()
        }
    }
}
