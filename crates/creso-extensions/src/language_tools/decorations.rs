//! The decoration sets of one open document: merged per report, moved along with edits and
//! queried for the visible range through an interval index.

use std::ops::Range;

use creso_core::Rope;
use creso_extension_api::language::decorations::{
    DecorationItems, DecorationSet, GutterIcon, HintSide, MAX_DECORATION_SETS, Tone, UnderlineStyle,
};
use ropey::LineType;

/// The kind of a stored set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DecorationKind {
    /// Gutter icons.
    Gutter,
    /// Background highlights.
    Background,
    /// Underlines.
    Underline,
    /// Inline hints.
    InlineHint,
}

/// A gutter icon.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GutterItem {
    /// The icon.
    pub icon: GutterIcon,
    /// Its color.
    pub tone: Tone,
    /// Text shown on hover.
    pub tooltip: Option<String>,
    /// Id sent with the set's command on a click.
    pub id: Option<String>,
}

/// An inline hint.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HintItem {
    /// The hint's text.
    pub text: String,
    /// Before or after its offset.
    pub side: HintSide,
    /// Its color.
    pub tone: Tone,
    /// Text shown on hover.
    pub tooltip: Option<String>,
    /// Id sent with the set's command on a click.
    pub id: Option<String>,
}

/// What an item draws.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ItemData {
    /// A gutter icon on the line that contains the item's start.
    Gutter(GutterItem),
    /// A background highlight.
    Background(Tone),
    /// An underline.
    Underline(Tone, UnderlineStyle),
    /// An inline hint at the item's start.
    Hint(HintItem),
}

/// One stored item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    /// Its range in the current text. Empty for gutter icons (the start of their line) and
    /// hints (their offset).
    pub range: Range<usize>,
    /// Unique in the document while the item lives, for clicks and tooltips.
    pub serial: u64,
    /// What it draws.
    pub data: ItemData,
}

/// A stored decoration set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredSet {
    /// The set's id.
    pub id: String,
    /// Its name for menus.
    pub title: String,
    /// The package command a click runs.
    pub command: Option<String>,
    /// Its kind.
    pub kind: DecorationKind,
    /// Items sorted by start.
    items: Vec<Item>,
    /// `max_ends[i]` is the largest end among `items[..=i]`, so a query can skip every item
    /// that ends before the queried range.
    max_ends: Vec<usize>,
}

impl StoredSet {
    /// The items, sorted by start.
    pub fn items(&self) -> &[Item] {
        &self.items
    }

    /// Items that touch `range`: they intersect it, or an empty item lies inside it (both ends
    /// included).
    pub fn within(&self, range: Range<usize>) -> impl Iterator<Item = &Item> {
        let first = self.max_ends.partition_point(|end| *end < range.start);
        self.items
            .get(first..)
            .unwrap_or_default()
            .iter()
            .take_while(move |item| item.range.start <= range.end)
            .filter(move |item| {
                if item.range.is_empty() {
                    range.contains(&item.range.start) || item.range.start == range.end
                } else {
                    item.range.end > range.start && item.range.start < range.end
                }
            })
    }

    fn reindex(&mut self) {
        let mut max = 0;
        self.max_ends = self
            .items
            .iter()
            .map(|item| {
                max = max.max(item.range.end);
                max
            })
            .collect();
    }
}

/// The decoration sets of one document.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DocumentDecorations {
    sets: Vec<StoredSet>,
    next_serial: u64,
    /// Grows with every change, so drawing can skip unchanged work.
    version: u64,
}

impl DocumentDecorations {
    /// The sets in the order they were first published.
    pub fn sets(&self) -> &[StoredSet] {
        &self.sets
    }

    /// Grows with every change of what is drawn.
    pub const fn version(&self) -> u64 {
        self.version
    }

    /// Whether there are no sets.
    pub const fn is_empty(&self) -> bool {
        self.sets.is_empty()
    }

    /// Takes the sets of a checked report for the current text: each replaces the set with the
    /// same id, an empty one removes it, and sets for which `hidden` holds are dropped. Returns
    /// whether anything changed; a report that would exceed [`MAX_DECORATION_SETS`] changes
    /// nothing.
    pub fn accept(
        &mut self,
        published: Vec<DecorationSet>,
        text: &Rope,
        hidden: impl Fn(&str) -> bool,
    ) -> bool {
        let mut sets = self.sets.clone();
        let mut changed = false;
        for set in published {
            let position = sets.iter().position(|stored| stored.id == set.id);
            if set.items.is_empty() || hidden(&set.id) {
                if let Some(position) = position {
                    sets.remove(position);
                    changed = true;
                }
                continue;
            }
            let Some(stored) = self.store(set, text) else {
                tracing::warn!("ignored a decoration set of an unsupported kind");
                continue;
            };
            match position.and_then(|position| sets.get_mut(position)) {
                Some(slot) => *slot = stored,
                None => sets.push(stored),
            }
            changed = true;
        }
        if !changed {
            return false;
        }
        if sets.len() > MAX_DECORATION_SETS {
            tracing::debug!("rejected decorations: too many sets");
            return false;
        }
        self.sets = sets;
        self.version = self.version.wrapping_add(1);
        true
    }

    /// The set as stored, or `None` for a kind this host does not know.
    fn store(&mut self, set: DecorationSet, text: &Rope) -> Option<StoredSet> {
        let title = set.display_title().to_owned();
        let mut serial = || {
            self.next_serial = self.next_serial.wrapping_add(1);
            self.next_serial
        };
        let (kind, mut items): (DecorationKind, Vec<Item>) = match set.items {
            DecorationItems::Gutter(marks) => (
                DecorationKind::Gutter,
                marks
                    .into_iter()
                    .map(|mark| {
                        let start = line_start(text, mark.line);
                        Item {
                            range: start..start,
                            serial: serial(),
                            data: ItemData::Gutter(GutterItem {
                                icon: mark.icon,
                                tone: mark.tone,
                                tooltip: mark.tooltip,
                                id: mark.id,
                            }),
                        }
                    })
                    .collect(),
            ),
            DecorationItems::Background(highlights) => (
                DecorationKind::Background,
                highlights
                    .into_iter()
                    .map(|item| Item {
                        range: item.range,
                        serial: serial(),
                        data: ItemData::Background(item.tone),
                    })
                    .collect(),
            ),
            DecorationItems::Underline(underlines) => (
                DecorationKind::Underline,
                underlines
                    .into_iter()
                    .map(|item| Item {
                        range: item.range,
                        serial: serial(),
                        data: ItemData::Underline(item.tone, item.style),
                    })
                    .collect(),
            ),
            DecorationItems::InlineHint(hints) => (
                DecorationKind::InlineHint,
                hints
                    .into_iter()
                    .map(|hint| Item {
                        range: hint.offset..hint.offset,
                        serial: serial(),
                        data: ItemData::Hint(HintItem {
                            text: hint.text,
                            side: hint.side,
                            tone: hint.tone,
                            tooltip: hint.tooltip,
                            id: hint.id,
                        }),
                    })
                    .collect(),
            ),
            _ => return None,
        };
        // Stable: hints at one offset keep the extension's order.
        items.sort_by_key(|item| item.range.start);
        let mut stored = StoredSet {
            id: set.id,
            title,
            command: set.command,
            kind,
            items,
            max_ends: Vec::new(),
        };
        stored.reindex();
        Some(stored)
    }

    /// Removes the set `id`. Returns whether it existed.
    pub fn remove(&mut self, id: &str) -> bool {
        let before = self.sets.len();
        self.sets.retain(|set| set.id != id);
        let removed = self.sets.len() != before;
        if removed {
            self.version = self.version.wrapping_add(1);
        }
        removed
    }

    /// Removes every set. Returns whether there were any.
    pub fn clear(&mut self) -> bool {
        let had = !self.sets.is_empty();
        self.sets.clear();
        if had {
            self.version = self.version.wrapping_add(1);
        }
        had
    }

    /// Moves the items for one edit: `range` of the previous text became `new_len` bytes.
    /// Highlights and underlines whose whole text was deleted disappear, and so do hints
    /// strictly inside the replaced range. Gutter icons stay on the line the edit leaves them.
    pub fn edit(&mut self, range: &Range<usize>, new_len: usize) {
        if self.sets.is_empty() {
            return;
        }
        for set in &mut self.sets {
            set.items.retain_mut(|item| {
                let empty = item.range.is_empty();
                let start = item.range.start;
                if matches!(item.data, ItemData::Hint(_))
                    && range.start < start
                    && start < range.end
                {
                    return false;
                }
                let new_start = shift_start(start, range, new_len);
                let new_end = if empty {
                    new_start
                } else {
                    shift_end(item.range.end, range, new_len).max(new_start)
                };
                item.range = new_start..new_end;
                empty || !item.range.is_empty()
            });
            set.reindex();
        }
        self.version = self.version.wrapping_add(1);
    }

    /// Items of the visible sets of `kind` that touch `range`, with their set.
    pub fn within(
        &self,
        kind: DecorationKind,
        range: Range<usize>,
    ) -> impl Iterator<Item = (&StoredSet, &Item)> {
        self.sets
            .iter()
            .filter(move |set| set.kind == kind)
            .flat_map(move |set| set.within(range.clone()).map(move |item| (set, item)))
    }

    /// The item with `serial` and its set.
    pub fn item(&self, serial: u64) -> Option<(&StoredSet, &Item)> {
        self.sets.iter().find_map(|set| {
            set.items
                .iter()
                .find(|item| item.serial == serial)
                .map(|item| (set, item))
        })
    }
}

/// Checks published sets against the text of their revision: gutter lines inside the text,
/// ranges and hint offsets on character boundaries.
///
/// # Errors
/// Names the broken rule.
pub fn check_decorations(sets: &[DecorationSet], text: &Rope) -> Result<(), &'static str> {
    let lines = text.len_lines(LineType::LF);
    let boundary = |offset: usize| offset <= text.len() && text.is_char_boundary(offset);
    for set in sets {
        let fits = match &set.items {
            DecorationItems::Gutter(marks) => marks.iter().all(|mark| mark.line < lines),
            DecorationItems::Background(items) => items
                .iter()
                .all(|item| boundary(item.range.start) && boundary(item.range.end)),
            DecorationItems::Underline(items) => items
                .iter()
                .all(|item| boundary(item.range.start) && boundary(item.range.end)),
            DecorationItems::InlineHint(items) => items.iter().all(|item| boundary(item.offset)),
            _ => return Err("unsupported decoration kind"),
        };
        if !fits {
            return Err("decoration outside the text or splitting a character");
        }
    }
    Ok(())
}

fn line_start(text: &Rope, line: usize) -> usize {
    let lines = text.len_lines(LineType::LF);
    text.line_to_byte_idx(line.min(lines.saturating_sub(1)), LineType::LF)
}

pub(super) const fn shift_start(offset: usize, edit: &Range<usize>, new_len: usize) -> usize {
    if offset < edit.start {
        offset
    } else if offset >= edit.end {
        offset - (edit.end - edit.start) + new_len
    } else {
        edit.start
    }
}

pub(super) const fn shift_end(offset: usize, edit: &Range<usize>, new_len: usize) -> usize {
    if offset <= edit.start {
        offset
    } else if offset >= edit.end {
        offset - (edit.end - edit.start) + new_len
    } else {
        edit.start + new_len
    }
}

#[cfg(test)]
mod tests;
