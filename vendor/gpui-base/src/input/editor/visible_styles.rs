//! CresoEdit patch: text styles the application computes for the visible lines only.

use std::{ops::Range, rc::Rc};

use gpui::{Context, HighlightStyle};
use ropey::Rope;

use super::{EditorMode, InputBaseState};

/// Styles an application computes for the lines an editor lays out.
///
/// Unlike [`super::TextDecorationCollection`], nothing is stored for the whole
/// buffer: the editor asks during layout, once per run of contiguous visible
/// lines, so the cost follows the viewport. Folded lines and, with a
/// highlighter, lines too long to highlight are never asked for.
///
/// The styles are composed over the syntax and semantic-token styles and under
/// decorations and diagnostics.
pub trait VisibleStyleProvider {
    /// Return ordered, non-overlapping styled ranges inside `range`, a byte range
    /// of `text` that covers whole lines (the last line break may be left out).
    fn styles(&self, text: &Rope, range: Range<usize>) -> Vec<(Range<usize>, HighlightStyle)>;
}

impl InputBaseState<EditorMode> {
    /// Set the provider of visible-line styles, or `None` to add none.
    ///
    /// The editor does not watch the provider. Notify the editor when what it
    /// would return changes for reasons other than an edit.
    pub fn set_visible_style_provider(
        &mut self,
        provider: Option<Rc<dyn VisibleStyleProvider>>,
        cx: &mut Context<Self>,
    ) {
        self.extras.visible_style_provider = provider;
        cx.notify();
    }
}
