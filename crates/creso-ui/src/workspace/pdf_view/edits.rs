//! Unsaved PDF edits: page order with added rotations, new highlights, undo/redo, dirty flag.
//!
//! Rendering reads `source` and `rotation` from here, so page edits show at once.

use creso_extensions::paged_api::{Markup, MarkupColor, PageRotation, SavePage};

/// Highlight colors offered in the toolbar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum HighlightColor {
    #[default]
    Yellow,
    Green,
    Blue,
    Pink,
}

impl HighlightColor {
    pub(crate) const ALL: [Self; 4] = [Self::Yellow, Self::Green, Self::Blue, Self::Pink];

    pub(crate) const fn rgb(self) -> [u8; 3] {
        match self {
            Self::Yellow => [255, 226, 64],
            Self::Green => [124, 220, 112],
            Self::Blue => [110, 182, 255],
            Self::Pink => [255, 128, 190],
        }
    }

    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Yellow => "Yellow",
            Self::Green => "Green",
            Self::Blue => "Blue",
            Self::Pink => "Pink",
        }
    }
}

/// One page of the edited document.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PageEntry {
    /// Page of the opened snapshot.
    pub(crate) source: u32,
    /// Rotation added by the user.
    pub(crate) rotation: PageRotation,
}

/// A highlight added in this session; quads are in the source page's points.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Highlight {
    pub(crate) id: u64,
    pub(crate) source: u32,
    pub(crate) quads: Vec<[f32; 4]>,
    pub(crate) color: HighlightColor,
}

#[derive(Debug, Clone, PartialEq, Default)]
struct State {
    pages: Vec<PageEntry>,
    highlights: Vec<Highlight>,
}

/// Why an edit was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EditError {
    /// Nothing to change.
    Nothing,
    /// A document must keep at least one page.
    LastPage,
}

/// Rotation direction for the page tools.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Turn {
    Left,
    Right,
}

/// Edits on top of the opened snapshot.
#[derive(Debug, Clone, Default)]
pub(crate) struct EditModel {
    state: State,
    saved: State,
    undo: Vec<State>,
    redo: Vec<State>,
    next_id: u64,
    /// The dirty state last reported by [`Self::dirty_change`].
    reported_dirty: bool,
}

const MAX_UNDO: usize = 200;

impl EditModel {
    /// Fresh edits for a document with `page_count` pages; clears the history.
    pub(crate) fn new(page_count: usize) -> Self {
        let pages = (0..page_count)
            .filter_map(|source| u32::try_from(source).ok())
            .map(|source| PageEntry {
                source,
                rotation: PageRotation::None,
            })
            .collect();
        let state = State {
            pages,
            highlights: Vec::new(),
        };
        Self {
            saved: state.clone(),
            state,
            undo: Vec::new(),
            redo: Vec::new(),
            next_id: 1,
            reported_dirty: false,
        }
    }

    pub(crate) fn pages(&self) -> &[PageEntry] {
        &self.state.pages
    }

    #[cfg(test)]
    pub(crate) fn highlights(&self) -> &[Highlight] {
        &self.state.highlights
    }

    /// Highlights on a source page.
    pub(crate) fn highlights_on(&self, source: u32) -> impl Iterator<Item = &Highlight> {
        self.state
            .highlights
            .iter()
            .filter(move |highlight| highlight.source == source)
    }

    pub(crate) fn is_dirty(&self) -> bool {
        self.state != self.saved
    }

    /// The new dirty state if it changed since the last call (for the unsaved-changes dot).
    pub(crate) fn dirty_change(&mut self) -> Option<bool> {
        let dirty = self.is_dirty();
        (dirty != std::mem::replace(&mut self.reported_dirty, dirty)).then_some(dirty)
    }

    pub(crate) const fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub(crate) const fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    fn change(&mut self, edit: impl FnOnce(&mut State)) -> Result<(), EditError> {
        let mut next = self.state.clone();
        edit(&mut next);
        if next == self.state {
            return Err(EditError::Nothing);
        }
        self.undo.push(std::mem::replace(&mut self.state, next));
        if self.undo.len() > MAX_UNDO {
            self.undo.remove(0);
        }
        self.redo.clear();
        Ok(())
    }

    /// Rotates the pages at display `indices`.
    pub(crate) fn rotate(&mut self, indices: &[usize], turn: Turn) -> Result<(), EditError> {
        self.change(|state| {
            for index in indices {
                if let Some(page) = state.pages.get_mut(*index) {
                    page.rotation = match turn {
                        Turn::Left => page.rotation.rotate_left(),
                        Turn::Right => page.rotation.rotate_right(),
                    };
                }
            }
        })
    }

    /// Deletes the pages at display `indices`; refuses to delete every page.
    pub(crate) fn delete(&mut self, indices: &[usize]) -> Result<(), EditError> {
        let remaining = (0..self.state.pages.len())
            .filter(|index| !indices.contains(index))
            .count();
        if remaining == 0 {
            return Err(EditError::LastPage);
        }
        self.change(|state| {
            let mut index = 0;
            state.pages.retain(|_| {
                let keep = !indices.contains(&index);
                index += 1;
                keep
            });
        })
    }

    /// Moves the pages at display `indices` (in display order) so they start at `target`, an
    /// insertion point in the current order (`0..=len`).
    pub(crate) fn move_pages(&mut self, indices: &[usize], target: usize) -> Result<(), EditError> {
        self.change(|state| {
            let mut sorted: Vec<usize> = indices
                .iter()
                .copied()
                .filter(|index| *index < state.pages.len())
                .collect();
            sorted.sort_unstable();
            sorted.dedup();
            let moving: Vec<PageEntry> = sorted
                .iter()
                .filter_map(|index| state.pages.get(*index).copied())
                .collect();
            let before = sorted.iter().filter(|index| **index < target).count();
            let mut index = 0;
            state.pages.retain(|_| {
                let keep = !sorted.contains(&index);
                index += 1;
                keep
            });
            let at = target.saturating_sub(before).min(state.pages.len());
            state.pages.splice(at..at, moving);
        })
    }

    /// Adds one highlight per `(source page, quads)` as a single undo step; returns their ids.
    pub(crate) fn add_highlights(
        &mut self,
        marks: Vec<(u32, Vec<[f32; 4]>)>,
        color: HighlightColor,
    ) -> Result<Vec<u64>, EditError> {
        let marks: Vec<_> = marks
            .into_iter()
            .filter(|(_, quads)| !quads.is_empty())
            .collect();
        if marks.is_empty() {
            return Err(EditError::Nothing);
        }
        let first = self.next_id;
        let ids: Vec<u64> = (first..).take(marks.len()).collect();
        self.change(|state| {
            for (id, (source, quads)) in ids.iter().zip(marks) {
                state.highlights.push(Highlight {
                    id: *id,
                    source,
                    quads,
                    color,
                });
            }
        })?;
        self.next_id += ids.len() as u64;
        Ok(ids)
    }

    /// Removes a highlight added in this session.
    pub(crate) fn remove_highlight(&mut self, id: u64) -> Result<(), EditError> {
        self.change(|state| state.highlights.retain(|highlight| highlight.id != id))
    }

    pub(crate) fn undo(&mut self) -> bool {
        let Some(previous) = self.undo.pop() else {
            return false;
        };
        self.redo.push(std::mem::replace(&mut self.state, previous));
        true
    }

    pub(crate) fn redo(&mut self) -> bool {
        let Some(next) = self.redo.pop() else {
            return false;
        };
        self.undo.push(std::mem::replace(&mut self.state, next));
        true
    }

    /// The `save` request for the current edits. Highlights on deleted pages are dropped.
    pub(crate) fn save_request(&self) -> (Vec<SavePage>, Vec<Markup>) {
        let pages: Vec<SavePage> = self
            .state
            .pages
            .iter()
            .map(|page| SavePage {
                source: page.source,
                rotation: page.rotation,
            })
            .collect();
        let markup = self
            .state
            .highlights
            .iter()
            .filter(|highlight| pages.iter().any(|page| page.source == highlight.source))
            .map(|highlight| Markup::Highlight {
                page: highlight.source,
                quads: highlight.quads.clone(),
                color: MarkupColor(highlight.color.rgb()),
            })
            .collect();
        (pages, markup)
    }
}

#[cfg(test)]
mod tests;
