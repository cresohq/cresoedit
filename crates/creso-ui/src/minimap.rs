//! Minimap beside the editor: a scaled-down overview of the whole file with the viewport,
//! Git changes, Find in File hits, and the selection. Clicking jumps, dragging scrolls.
//!
//! Performance model:
//! - The picture (one row of syntax-colored blocks per line) is rasterized off the UI thread
//!   into one GPU image per buffer revision and size, and painted as a single sprite per frame.
//! - After an edit, only the changed lines are restyled (`lines::changed_lines`); the rest of the
//!   picture is reused. Work waits until typing pauses.
//! - Scrolling only moves the viewport rectangle; markers are cached per revision.
//! - Everything is driven from the minimap's paint, so a minimap that is off or not shown does no
//!   work at all.

mod element;
mod layout;
mod lines;
mod markers;
mod raster;
mod refresh;

use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use creso_core::Rope;
use creso_git::GutterChangeKind;
use creso_kit::{RenderImage, Task};

pub(crate) use self::element::render_minimap;
use self::lines::{LineRuns, Rgba8};
use self::markers::{MarkerKey, MinimapMarker};
use self::raster::RasterSpec;

/// Shared handle to one editor's minimap state. Cloning shares the state.
#[derive(Clone, Default)]
pub(crate) struct Minimap(Rc<RefCell<MinimapState>>);

impl std::fmt::Debug for Minimap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Minimap").finish_non_exhaustive()
    }
}

impl Minimap {
    /// Records the Git changes of `text`, shown beside the picture. Returns whether they are on
    /// other lines than before: typing in a line only moves the bytes of those after it.
    pub(crate) fn set_git_marks(
        &self,
        marks: Vec<(GutterChangeKind, Range<usize>)>,
        text: &Rope,
    ) -> bool {
        let lines: Vec<_> = marks
            .iter()
            .map(|(kind, range)| (*kind, markers::byte_range_lines(text, range)))
            .collect();
        let mut state = self.0.borrow_mut();
        state.git_marks = Rc::from(marks);
        if state.git_lines == lines {
            return false;
        }
        state.git_lines = lines;
        state.git_generation = state.git_generation.wrapping_add(1);
        true
    }

    /// The Git changes last recorded with [`Self::set_git_marks`].
    pub(crate) fn git_marks(&self) -> Rc<[(GutterChangeKind, Range<usize>)]> {
        Rc::clone(&self.0.borrow().git_marks)
    }

    /// Whether the file turned out to be in large-file mode, where the minimap is hidden.
    pub(crate) fn is_large_file(&self) -> bool {
        self.0.borrow().large
    }

    /// Lines generation the current picture shows; `None` before the first picture.
    #[cfg(test)]
    pub(crate) fn picture_generation(&self) -> Option<u64> {
        self.0
            .borrow()
            .picture
            .as_ref()
            .map(|picture| picture.lines_generation)
    }

    /// Drops the picture and cancels pending work, e.g. when the minimap is turned off.
    pub(crate) fn release(&self) {
        let mut fresh = MinimapState::default();
        let old = {
            let mut state = self.0.borrow_mut();
            fresh.git_marks = Rc::clone(&state.git_marks);
            fresh.git_lines = std::mem::take(&mut state.git_lines);
            fresh.git_generation = state.git_generation;
            std::mem::replace(&mut *state, fresh)
        };
        // Retires the picture and cancels the refresh task.
        drop(old);
    }
}

/// Theme colors and settings the line runs were built with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct StyleKey {
    /// Identity of the theme's syntax colors.
    syntax: usize,
    foreground: Rgba8,
    background: Rgba8,
    tab_size: u16,
}

/// What the current frame wants to show; written by every paint, read by the refresh task.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Target {
    revision: u64,
    style: StyleKey,
    width: u32,
    height: u32,
    row_height: f32,
    column_width: f32,
}

impl Target {
    const fn raster_spec(&self) -> RasterSpec {
        RasterSpec {
            width: self.width,
            height: self.height,
            row_height: self.row_height,
            column_width: self.column_width,
            background: self.style.background,
        }
    }
}

/// The uploaded picture and what it was drawn from.
struct Picture {
    image: Arc<RenderImage>,
    spec: RasterSpec,
    lines_generation: u64,
}

#[derive(Default)]
struct MinimapState {
    /// Runs per line of `text`.
    lines: Arc<Vec<LineRuns>>,
    /// The text `lines` show, to find the changed lines after an edit.
    text: Option<Rope>,
    /// Editor revision and style `lines` were built for.
    lines_revision: Option<u64>,
    lines_style: Option<StyleKey>,
    /// Bumped whenever `lines` change, so the picture knows it is stale.
    lines_generation: u64,
    /// Full rebuilds without any syntax color left; the highlighter may still be parsing.
    uncolored_retries: u8,
    retry_colors: bool,
    /// Recently edited lines to restyle once more after the highlighter had time to reparse.
    recheck: Option<Range<usize>>,
    /// The file is in large-file mode: no picture, no work.
    large: bool,
    /// Revision the large-file check last ran for.
    large_revision: Option<u64>,
    picture: Option<Picture>,
    target: Option<Target>,
    git_marks: Rc<[(GutterChangeKind, Range<usize>)]>,
    /// The first and last line of each of `git_marks`.
    git_lines: Vec<(GutterChangeKind, (usize, usize))>,
    git_generation: u64,
    markers: Option<(MarkerKey, Rc<[MinimapMarker]>)>,
    /// Where the pointer grabbed the viewport rectangle while dragging.
    drag: Option<layout::Drag>,
    busy: bool,
    task: Option<Task<()>>,
}

impl MinimapState {
    fn lines_stale(&self, target: &Target) -> bool {
        self.retry_colors
            || self.recheck.is_some()
            || self.lines_revision != Some(target.revision)
            || self.lines_style != Some(target.style)
    }

    fn picture_stale(&self, target: &Target) -> bool {
        self.picture.as_ref().is_none_or(|picture| {
            picture.spec != target.raster_spec()
                || picture.lines_generation != self.lines_generation
        })
    }

    fn stale(&self) -> bool {
        !self.large
            && self
                .target
                .is_some_and(|target| self.lines_stale(&target) || self.picture_stale(&target))
    }
}

impl Drop for MinimapState {
    fn drop(&mut self) {
        if let Some(picture) = self.picture.take() {
            retire_image(picture.image);
        }
    }
}

thread_local! {
    /// Replaced or released pictures, removed from the GPU atlas on the next minimap paint.
    static RETIRED_IMAGES: RefCell<Vec<Arc<RenderImage>>> = const { RefCell::new(Vec::new()) };
}

fn retire_image(image: Arc<RenderImage>) {
    RETIRED_IMAGES.with(|retired| retired.borrow_mut().push(image));
}

fn has_retired_images() -> bool {
    RETIRED_IMAGES.with(|retired| !retired.borrow().is_empty())
}

fn take_retired_images() -> Vec<Arc<RenderImage>> {
    RETIRED_IMAGES.with(|retired| std::mem::take(&mut *retired.borrow_mut()))
}

/// Removes released pictures from every window's GPU atlas. Run it outside window updates
/// (e.g. with `App::defer`), so no window is skipped.
pub(crate) fn drop_retired_images(cx: &mut creso_kit::App) {
    for image in take_retired_images() {
        cx.drop_image(image, None);
    }
}

#[cfg(test)]
mod tests {
    use creso_core::Rope;
    use creso_git::GutterChangeKind::Modified;

    use super::Minimap;

    #[test]
    fn git_marks_change_with_their_lines_not_with_the_bytes_before_them() {
        let minimap = Minimap::default();
        let marks = |range| vec![(Modified, range)];
        assert!(minimap.set_git_marks(marks(4..8), &Rope::from("one\ntwo\n")));
        // Typed in the first line: the mark still has the second.
        assert!(!minimap.set_git_marks(marks(5..9), &Rope::from("one!\ntwo\n")));
        assert_eq!(*minimap.git_marks(), [(Modified, 5..9)]);
        // A line added above it, and the mark gone.
        assert!(minimap.set_git_marks(marks(6..10), &Rope::from("one!\n\ntwo\n")));
        assert!(minimap.set_git_marks(Vec::new(), &Rope::from("one!\n\ntwo\n")));
        assert!(!minimap.set_git_marks(Vec::new(), &Rope::default()));
    }
}
