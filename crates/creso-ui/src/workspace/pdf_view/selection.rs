//! Text selection on PDF pages: hit testing character boxes, words, ranges across pages, the
//! selected text in reading order, and one box per line for drawing and highlights.
//!
//! Positions are carets between characters of a page's text layer (`0..=chars.len()`), on a
//! page given by its display index.

use std::ops::Range;

use creso_extensions::paged_api::TextChar;

/// A caret on one page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct TextPoint {
    /// Display index of the page.
    pub(crate) page: usize,
    /// Caret between characters.
    pub(crate) caret: usize,
}

/// An anchor and a moving head.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Selection {
    pub(crate) anchor: TextPoint,
    pub(crate) head: TextPoint,
}

impl Selection {
    pub(crate) const fn caret(point: TextPoint) -> Self {
        Self {
            anchor: point,
            head: point,
        }
    }

    /// Start and end in document order.
    pub(crate) fn ordered(&self) -> (TextPoint, TextPoint) {
        if self.anchor <= self.head {
            (self.anchor, self.head)
        } else {
            (self.head, self.anchor)
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.anchor == self.head
    }

    /// The selected character range of each page, given each page's character count.
    /// Pages without loaded text (`None`) are skipped.
    pub(crate) fn page_ranges(
        &self,
        page_len: impl Fn(usize) -> Option<usize>,
    ) -> Vec<(usize, Range<usize>)> {
        let (start, end) = self.ordered();
        (start.page..=end.page)
            .filter_map(|page| {
                let len = page_len(page)?;
                let from = if page == start.page { start.caret } else { 0 };
                let to = if page == end.page { end.caret } else { len };
                let range = from.min(len)..to.min(len);
                (!range.is_empty()).then_some((page, range))
            })
            .collect()
    }
}

/// The caret closest to `point` (page points): the nearest box, preferring boxes on the same
/// line, then the side of that box the point is on. `None` when the page has no boxes.
pub(crate) fn hit_caret(chars: &[TextChar], (x, y): (f32, f32)) -> Option<usize> {
    let mut best: Option<(f32, f32, usize, [f32; 4])> = None;
    for (index, entry) in chars.iter().enumerate() {
        let Some(rect) = entry.rect else {
            continue;
        };
        let [x0, y0, x1, y1] = rect;
        let dy = if y < y0 {
            y0 - y
        } else if y > y1 {
            y - y1
        } else {
            0.0
        };
        let dx = if x < x0 {
            x0 - x
        } else if x > x1 {
            x - x1
        } else {
            0.0
        };
        let better = best.is_none_or(|(best_dy, best_dx, _, _)| {
            dy < best_dy || ((dy - best_dy).abs() < f32::EPSILON && dx < best_dx)
        });
        if better {
            best = Some((dy, dx, index, rect));
        }
    }
    best.map(|(_, _, index, [x0, _, x1, _])| {
        if x < f32::midpoint(x0, x1) {
            index
        } else {
            index + 1
        }
    })
}

/// The word around `caret` (letters, digits, and `_`), or the single character there.
pub(crate) fn word_at(chars: &[TextChar], caret: usize) -> Range<usize> {
    let is_word = |index: usize| {
        chars
            .get(index)
            .is_some_and(|entry| entry.c.is_alphanumeric() || entry.c == '_')
    };
    let index = if is_word(caret) || caret == 0 {
        caret
    } else {
        caret - 1
    };
    if !is_word(index) {
        return index..(index + 1).min(chars.len());
    }
    let mut start = index;
    while start > 0 && is_word(start - 1) {
        start -= 1;
    }
    let mut end = index;
    while is_word(end) {
        end += 1;
    }
    start..end
}

/// Text of `ranges` in order; pages are separated by a line break.
pub(crate) fn selected_text<'a>(
    ranges: &[(usize, Range<usize>)],
    chars_of: impl Fn(usize) -> Option<&'a [TextChar]>,
) -> String {
    let mut text = String::new();
    let mut previous_page = None;
    for (page, range) in ranges {
        let Some(chars) = chars_of(*page) else {
            continue;
        };
        if previous_page.is_some_and(|previous| previous != *page) && !text.ends_with('\n') {
            text.push('\n');
        }
        text.extend(
            chars
                .get(range.clone())
                .unwrap_or_default()
                .iter()
                .map(|entry| entry.c),
        );
        previous_page = Some(*page);
    }
    text
}

/// One box per line covering the characters of `range` that have boxes. A new line starts when
/// a box is not vertically centered within the current line, or text jumps back to the left.
pub(crate) fn line_boxes(chars: &[TextChar], range: Range<usize>) -> Vec<[f32; 4]> {
    let mut lines: Vec<[f32; 4]> = Vec::new();
    for rect in chars
        .get(range)
        .unwrap_or_default()
        .iter()
        .filter_map(|entry| entry.rect)
    {
        let [x0, y0, x1, y1] = rect;
        let center = f32::midpoint(y0, y1);
        match lines.last_mut() {
            Some(line) if center >= line[1] && center <= line[3] && x0 >= line[0] - (y1 - y0) => {
                *line = [
                    line[0].min(x0),
                    line[1].min(y0),
                    line[2].max(x1),
                    line[3].max(y1),
                ];
            }
            _ => lines.push(rect),
        }
    }
    lines.retain(|[x0, y0, x1, y1]| x1 > x0 && y1 > y0);
    lines
}

#[cfg(test)]
mod tests;
