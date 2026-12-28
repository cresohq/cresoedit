//! The blank rows of one editor, shared by the features that need some.
//!
//! An editor asks a single provider for its spacers. This one joins the rows of the merge
//! conflict bars and of an inline edit, and is only attached while there are any.

use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;

use creso_kit::component::input::{EditorState, Spacer, SpacerProvider};
use creso_kit::{App, Entity};

/// Blank rows an editor shows beside one buffer row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SpacerRows {
    pub(crate) row: usize,
    pub(crate) rows: usize,
    pub(crate) above: bool,
}

/// Who the rows belong to. Rows of an inline edit stand closer to their line than those of a
/// conflict.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SpacerLayer {
    Conflicts,
    InlineEdit,
}

#[derive(Default)]
struct Layers {
    conflicts: Vec<SpacerRows>,
    inline_edit: Vec<SpacerRows>,
    attached: bool,
}

/// Handle to the blank rows of one editor; clones share them.
#[derive(Clone, Default)]
pub(crate) struct EditorSpacers(Rc<RefCell<Layers>>);

/// What the editor has to do after its rows changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Change {
    None,
    Attach,
    Refresh,
    Detach,
}

impl EditorSpacers {
    /// Replaces the rows of `layer` and tells `editor` when that changed anything.
    pub(crate) fn set(
        &self,
        layer: SpacerLayer,
        rows: Vec<SpacerRows>,
        editor: &Entity<EditorState>,
        cx: &mut App,
    ) {
        match self.replace(layer, rows) {
            Change::None => {}
            Change::Attach => {
                let provider: Rc<dyn SpacerProvider> = Rc::new(self.clone());
                editor.update(cx, |state, cx| {
                    state.set_spacer_provider(Some(provider), cx);
                });
            }
            Change::Refresh => editor.update(cx, EditorState::refresh_spacers),
            Change::Detach => editor.update(cx, |state, cx| state.set_spacer_provider(None, cx)),
        }
    }

    fn replace(&self, layer: SpacerLayer, mut rows: Vec<SpacerRows>) -> Change {
        rows.retain(|spacer| spacer.rows > 0);
        let mut layers = self.0.borrow_mut();
        let current = match layer {
            SpacerLayer::Conflicts => &mut layers.conflicts,
            SpacerLayer::InlineEdit => &mut layers.inline_edit,
        };
        if *current == rows {
            return Change::None;
        }
        *current = rows;
        let needed = !layers.conflicts.is_empty() || !layers.inline_edit.is_empty();
        let attached = std::mem::replace(&mut layers.attached, needed);
        match (attached, needed) {
            (false, true) => Change::Attach,
            (true, true) => Change::Refresh,
            (true, false) => Change::Detach,
            (false, false) => Change::None,
        }
    }

    /// How many rows an inline edit takes above or below buffer row `row`.
    pub(crate) fn inline_edit_rows(&self, row: usize, above: bool) -> usize {
        self.0
            .borrow()
            .inline_edit
            .iter()
            .filter(|spacer| spacer.row == row && spacer.above == above)
            .map(|spacer| spacer.rows)
            .sum()
    }

    /// The rows beside the buffer rows `lines`, from top to bottom at each place.
    fn rows_in(&self, lines: &Range<usize>) -> Vec<SpacerRows> {
        let layers = self.0.borrow();
        // At one place the editor keeps the given order.
        let above = |spacer: &&SpacerRows| spacer.above;
        let below = |spacer: &&SpacerRows| !spacer.above;
        layers
            .conflicts
            .iter()
            .filter(above)
            .chain(layers.inline_edit.iter())
            .chain(layers.conflicts.iter().filter(below))
            .filter(|spacer| lines.contains(&spacer.row))
            .copied()
            .collect()
    }
}

impl SpacerProvider for EditorSpacers {
    fn spacers(&self, lines: Range<usize>, _: &App) -> Vec<Spacer> {
        self.rows_in(&lines)
            .into_iter()
            .map(|spacer| {
                if spacer.above {
                    Spacer::above(spacer.row, spacer.rows)
                } else {
                    Spacer::below(spacer.row, spacer.rows)
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::{Change, EditorSpacers, SpacerLayer, SpacerRows};

    const fn rows(row: usize, rows: usize, above: bool) -> SpacerRows {
        SpacerRows { row, rows, above }
    }

    #[test]
    fn a_provider_is_attached_only_while_there_are_rows() {
        let spacers = EditorSpacers::default();
        let conflicts = vec![rows(3, 1, true)];
        assert_eq!(
            spacers.replace(SpacerLayer::Conflicts, vec![]),
            Change::None
        );
        assert_eq!(
            spacers.replace(SpacerLayer::Conflicts, conflicts.clone()),
            Change::Attach
        );
        assert_eq!(
            spacers.replace(SpacerLayer::Conflicts, conflicts),
            Change::None
        );
        assert_eq!(
            spacers.replace(SpacerLayer::InlineEdit, vec![rows(3, 2, true)]),
            Change::Refresh
        );
        assert_eq!(
            spacers.replace(SpacerLayer::Conflicts, vec![]),
            Change::Refresh
        );
        // Rows without any height count as none.
        assert_eq!(
            spacers.replace(SpacerLayer::InlineEdit, vec![rows(3, 0, true)]),
            Change::Detach
        );
    }

    #[test]
    fn an_inline_edit_stands_closer_to_its_line() {
        let spacers = EditorSpacers::default();
        let conflict = [rows(3, 1, true), rows(3, 4, false)];
        let inline = [rows(3, 2, true), rows(3, 5, false)];
        spacers.replace(SpacerLayer::Conflicts, conflict.to_vec());
        spacers.replace(SpacerLayer::InlineEdit, inline.to_vec());
        assert_eq!(
            spacers.rows_in(&(0..10)),
            [conflict[0], inline[0], inline[1], conflict[1]]
        );
        assert_eq!(spacers.rows_in(&(4..10)), []);
        assert_eq!(spacers.inline_edit_rows(3, true), 2);
        assert_eq!(spacers.inline_edit_rows(3, false), 5);
        assert_eq!(spacers.inline_edit_rows(2, true), 0);
    }
}
