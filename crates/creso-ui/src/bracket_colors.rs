//! Bracket pair colors: the palette taken from the active theme and the per-editor provider
//! that colors the brackets of the visible lines.

use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::rc::Rc;

use creso_core::theme::TerminalAnsiPalette;
use creso_core::{BracketDepthCache, BracketToken, LanguageId, Rope};
use creso_kit::base::input::VisibleStyleProvider;
use creso_kit::{HighlightStyle, Hsla, rgb};

/// Theme terminal colors used for nesting levels, in order: yellow, magenta, blue.
const LEVEL_ANSI_INDEXES: [usize; 3] = [3, 5, 4];
/// Theme terminal color used for a closing bracket with nothing to close: red.
const UNMATCHED_ANSI_INDEX: usize = 1;
/// Used when a theme's terminal palette lacks an entry (never for complete palettes).
const FALLBACK_LEVELS: [u32; 3] = [0x00ff_d700, 0x00da_70d6, 0x0017_9fff];
const FALLBACK_UNMATCHED: u32 = 0x00ff_5555;

/// Colors for bracket nesting levels, cycling, plus one for unmatched closing brackets.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct BracketPalette {
    levels: Vec<Hsla>,
    unmatched: Hsla,
}

impl BracketPalette {
    /// Takes the palette from a theme's terminal colors, which every theme has (themes that
    /// define none inherit the default theme's).
    pub(crate) fn from_ansi(ansi: &TerminalAnsiPalette) -> Self {
        let color = |index: usize, fallback: u32| -> Hsla {
            rgb(ansi.0.get(index).copied().unwrap_or(fallback)).into()
        };
        Self {
            levels: LEVEL_ANSI_INDEXES
                .iter()
                .zip(FALLBACK_LEVELS)
                .map(|(&index, fallback)| color(index, fallback))
                .collect(),
            unmatched: color(UNMATCHED_ANSI_INDEX, FALLBACK_UNMATCHED),
        }
    }

    /// The color of `token`: its level's color, cycling through the palette.
    pub(crate) fn color_for(&self, token: &BracketToken) -> Hsla {
        if token.unmatched {
            return self.unmatched;
        }
        let count = u32::try_from(self.levels.len()).unwrap_or(u32::MAX).max(1);
        usize::try_from(token.level % count)
            .ok()
            .and_then(|index| self.levels.get(index))
            .copied()
            .unwrap_or(self.unmatched)
    }
}

/// One-byte styled ranges for `tokens`. Brackets are ASCII, so each is exactly one byte.
pub(crate) fn bracket_styles(
    tokens: &[BracketToken],
    palette: &BracketPalette,
) -> Vec<(Range<usize>, HighlightStyle)> {
    tokens
        .iter()
        .map(|token| {
            let style = HighlightStyle {
                color: Some(palette.color_for(token)),
                ..HighlightStyle::default()
            };
            (token.offset..token.offset + 1, style)
        })
        .collect()
}

/// Colors the brackets of the lines an editor lays out, keeping depth across edits.
#[derive(Debug)]
pub(crate) struct BracketColorizer {
    language: LanguageId,
    cache: RefCell<BracketDepthCache>,
    palette: RefCell<Rc<BracketPalette>>,
    /// Text length the cache was last brought up to date for. A text replaced without an edit
    /// event (reload from disk) changes it, which clears the cache.
    text_len: Cell<usize>,
    tokens: RefCell<Vec<BracketToken>>,
}

impl BracketColorizer {
    /// A colorizer for `language`, or `None` when brackets are not colored in it.
    pub(crate) fn new(
        language: LanguageId,
        palette: Rc<BracketPalette>,
        text_len: usize,
    ) -> Option<Self> {
        BracketDepthCache::for_language(language).map(|cache| Self {
            language,
            cache: RefCell::new(cache),
            palette: RefCell::new(palette),
            text_len: Cell::new(text_len),
            tokens: RefCell::new(Vec::new()),
        })
    }

    pub(crate) const fn language(&self) -> LanguageId {
        self.language
    }

    /// Records an edit starting on `first_line` that left the text `text_len` bytes long.
    pub(crate) fn edited(&self, first_line: usize, text_len: usize) {
        if let Ok(mut cache) = self.cache.try_borrow_mut() {
            cache.invalidate_from_line(first_line);
            self.text_len.set(text_len);
        }
    }

    /// Records the edits of one editor event. An empty list (token-aware undo) does not say what
    /// changed, so it rescans from the top with the length `current_len` reports.
    pub(crate) fn follow_edits(
        &self,
        edits: &[(creso_kit::component::input::InputEdit, Rope)],
        current_len: impl FnOnce() -> usize,
    ) {
        let first_line = edits.iter().map(|(e, _)| e.start_position.row).min();
        let text_len = edits
            .last()
            .map_or_else(current_len, |(_, rope)| rope.len());
        self.edited(first_line.unwrap_or(0), text_len);
    }

    /// Switches to `palette`. Returns whether the colors changed.
    pub(crate) fn set_palette(&self, palette: Rc<BracketPalette>) -> bool {
        let Ok(mut current) = self.palette.try_borrow_mut() else {
            return false;
        };
        if **current == *palette {
            return false;
        }
        *current = palette;
        true
    }
}

impl VisibleStyleProvider for BracketColorizer {
    fn styles(&self, text: &Rope, range: Range<usize>) -> Vec<(Range<usize>, HighlightStyle)> {
        let (Ok(mut cache), Ok(mut tokens), Ok(palette)) = (
            self.cache.try_borrow_mut(),
            self.tokens.try_borrow_mut(),
            self.palette.try_borrow(),
        ) else {
            return Vec::new();
        };
        if self.text_len.get() != text.len() {
            cache.clear();
            self.text_len.set(text.len());
        }
        tokens.clear();
        cache.brackets_in(text, range, &mut tokens);
        bracket_styles(&tokens, &palette)
    }
}

#[cfg(test)]
mod tests;
