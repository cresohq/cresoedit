//! Unsaved edits: page order with added rotations, new highlights, undo/redo, dirty flag.
//!
//! Every change is an [`Edit`], a small serializable step. The same step is recorded for
//! crash recovery and replayed by `editor.restore`, so ids and results come out the same.

use serde::{Deserialize, Serialize};

use crate::model::{Markup, Rotation, SavePage};

/// Highlight colors offered in the toolbar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HighlightColor {
    /// Yellow.
    #[default]
    Yellow,
    /// Green.
    Green,
    /// Blue.
    Blue,
    /// Pink.
    Pink,
}

impl HighlightColor {
    /// Every color, in toolbar order.
    pub const ALL: [Self; 4] = [Self::Yellow, Self::Green, Self::Blue, Self::Pink];

    /// The fill color.
    pub const fn rgb(self) -> [u8; 3] {
        match self {
            Self::Yellow => [255, 226, 64],
            Self::Green => [124, 220, 112],
            Self::Blue => [110, 182, 255],
            Self::Pink => [255, 128, 190],
        }
    }

    /// The name shown in the toolbar.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Yellow => "Yellow",
            Self::Green => "Green",
            Self::Blue => "Blue",
            Self::Pink => "Pink",
        }
    }

    /// The next color in toolbar order.
    #[must_use]
    pub fn next(self) -> Self {
        let index = Self::ALL
            .iter()
            .position(|color| *color == self)
            .unwrap_or(0);
        Self::ALL
            .get((index + 1) % Self::ALL.len())
            .copied()
            .unwrap_or_default()
    }
}

/// One page of the edited document.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PageEntry {
    /// Page of the opened file.
    pub source: u32,
    /// Rotation added by the user.
    pub rotation: Rotation,
}

/// A highlight added since the file was opened; quads are in the source page's points.
#[derive(Debug, Clone, PartialEq)]
pub struct Highlight {
    /// Unique within the document.
    pub id: u64,
    /// Page of the opened file.
    pub source: u32,
    /// One box per line.
    pub quads: Vec<[f32; 4]>,
    /// Fill color.
    pub color: HighlightColor,
}

/// Rotation direction for the page tools.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Turn {
    /// Counterclockwise.
    Left,
    /// Clockwise.
    Right,
}

/// One change, with display page indices as they were when it was made.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(tag = "edit", rename_all = "snake_case")]
pub enum Edit {
    /// Rotate pages.
    Rotate {
        /// Display indices.
        pages: Vec<usize>,
        /// Direction.
        turn: Turn,
    },
    /// Delete pages.
    Delete {
        /// Display indices.
        pages: Vec<usize>,
    },
    /// Move pages so they start at the insertion point `target` (`0..=len`).
    Move {
        /// Display indices.
        pages: Vec<usize>,
        /// Insertion point in the order before the move.
        target: usize,
    },
    /// Add one highlight per `(source page, quads)` as one step.
    Highlight {
        /// Source page and boxes of each highlight.
        marks: Vec<(u32, Vec<[f32; 4]>)>,
        /// Fill color.
        color: HighlightColor,
    },
    /// Remove a highlight added since opening.
    Unhighlight {
        /// Its id.
        id: u64,
    },
    /// Undo the last change.
    Undo,
    /// Redo the last undone change.
    Redo,
}

/// Why an edit was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditError {
    /// Nothing to change.
    Nothing,
    /// A document must keep at least one page.
    LastPage,
}

#[derive(Debug, Clone, PartialEq, Default)]
struct State {
    pages: Vec<PageEntry>,
    highlights: Vec<Highlight>,
}

/// Edits on top of the opened file.
#[derive(Debug, Clone, Default)]
pub struct EditModel {
    state: State,
    saved: State,
    undo: Vec<State>,
    redo: Vec<State>,
    next_id: u64,
}

const MAX_UNDO: usize = 200;

impl EditModel {
    /// Fresh edits for a document with `page_count` pages.
    pub fn new(page_count: usize) -> Self {
        let pages = (0..page_count)
            .filter_map(|source| u32::try_from(source).ok())
            .map(|source| PageEntry {
                source,
                rotation: Rotation::None,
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
        }
    }

    /// The pages in display order.
    pub fn pages(&self) -> &[PageEntry] {
        &self.state.pages
    }

    /// Every highlight added since opening.
    pub fn highlights(&self) -> &[Highlight] {
        &self.state.highlights
    }

    /// Highlights on a source page.
    pub fn highlights_on(&self, source: u32) -> impl Iterator<Item = &Highlight> {
        self.state
            .highlights
            .iter()
            .filter(move |highlight| highlight.source == source)
    }

    /// Whether the edits differ from the saved state.
    pub fn is_dirty(&self) -> bool {
        self.state != self.saved
    }

    /// Whether there is a change to undo.
    pub const fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    /// Whether there is a change to redo.
    pub const fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Marks the current state as the saved one (recovery of a save without writing).
    pub fn mark_saved(&mut self) {
        self.saved = self.state.clone();
    }

    /// Applies one edit.
    ///
    /// # Errors
    /// [`EditError::Nothing`] when nothing changes, [`EditError::LastPage`] when every page
    /// would be deleted.
    pub fn apply(&mut self, edit: &Edit) -> Result<(), EditError> {
        match edit {
            Edit::Rotate { pages, turn } => self.change(|state| {
                for index in pages {
                    if let Some(page) = state.pages.get_mut(*index) {
                        page.rotation = match turn {
                            Turn::Left => page.rotation.rotate_left(),
                            Turn::Right => page.rotation.rotate_right(),
                        };
                    }
                }
            }),
            Edit::Delete { pages } => {
                let remaining = (0..self.state.pages.len())
                    .filter(|index| !pages.contains(index))
                    .count();
                if remaining == 0 {
                    return Err(EditError::LastPage);
                }
                self.change(|state| retain_indices(&mut state.pages, pages))
            }
            Edit::Move { pages, target } => self.change(|state| move_pages(state, pages, *target)),
            Edit::Highlight { marks, color } => self.add_highlights(marks, *color),
            Edit::Unhighlight { id } => {
                self.change(|state| state.highlights.retain(|highlight| highlight.id != *id))
            }
            Edit::Undo => self.step(true),
            Edit::Redo => self.step(false),
        }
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

    fn add_highlights(
        &mut self,
        marks: &[(u32, Vec<[f32; 4]>)],
        color: HighlightColor,
    ) -> Result<(), EditError> {
        let marks: Vec<_> = marks
            .iter()
            .filter(|(_, quads)| !quads.is_empty())
            .collect();
        if marks.is_empty() {
            return Err(EditError::Nothing);
        }
        let first = self.next_id;
        self.change(|state| {
            for ((source, quads), id) in marks.iter().zip(first..) {
                state.highlights.push(Highlight {
                    id,
                    source: *source,
                    quads: quads.clone(),
                    color,
                });
            }
        })?;
        self.next_id += marks.len() as u64;
        Ok(())
    }

    fn step(&mut self, back: bool) -> Result<(), EditError> {
        let (from, to) = if back {
            (&mut self.undo, &mut self.redo)
        } else {
            (&mut self.redo, &mut self.undo)
        };
        let next = from.pop().ok_or(EditError::Nothing)?;
        to.push(std::mem::replace(&mut self.state, next));
        Ok(())
    }

    /// The pages and highlights to write. Highlights on deleted pages are dropped.
    pub fn save_request(&self) -> (Vec<SavePage>, Vec<Markup>) {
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
            .map(|highlight| Markup {
                page: highlight.source,
                quads: highlight.quads.clone(),
                color: highlight.color.rgb(),
            })
            .collect();
        (pages, markup)
    }
}

/// Removes the entries at `indices`.
fn retain_indices(pages: &mut Vec<PageEntry>, indices: &[usize]) {
    let mut index = 0;
    pages.retain(|_| {
        let keep = !indices.contains(&index);
        index += 1;
        keep
    });
}

fn move_pages(state: &mut State, indices: &[usize], target: usize) {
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
    retain_indices(&mut state.pages, &sorted);
    let at = target.saturating_sub(before).min(state.pages.len());
    state.pages.splice(at..at, moving);
}

#[cfg(test)]
mod tests;
