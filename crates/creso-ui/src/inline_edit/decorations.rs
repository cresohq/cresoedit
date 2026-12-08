//! The rows an inline edit takes in the editor: blank spacer rows for the prompt field and the
//! added lines, and tinted rows for the target (while asking) or the removed lines (proposal).

use std::ops::Range;
use std::rc::Rc;

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::input::{
    EditorState, LineDecoration, LineDecorationProvider, Spacer, SpacerProvider,
};
use gpui_kit::{App, Entity};

use super::diff::{BlockLayout, SpacerRows, prompt_rows};
use super::{InlineEdit, Phase};

/// Tinted rows of an inline edit.
#[derive(Debug, Clone, PartialEq, Eq)]
struct TintedRows {
    rows: Range<usize>,
    removed: bool,
}

impl LineDecorationProvider for TintedRows {
    fn line_decorations(&self, rows: Range<usize>, cx: &App) -> Vec<LineDecoration> {
        let theme = cx.theme();
        let color = if self.removed {
            theme.danger.opacity(0.18)
        } else {
            theme.primary.opacity(0.08)
        };
        let start = self.rows.start.max(rows.start);
        let end = self.rows.end.min(rows.end);
        (start..end)
            .map(|row| LineDecoration::new(row).with_background(color))
            .collect()
    }
}

/// What an inline edit last gave its editor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct EditorRows {
    pub(super) layout: BlockLayout,
    tint: TintedRows,
}

/// The blank rows of an inline edit.
struct BlankRows(Vec<SpacerRows>);

impl SpacerProvider for BlankRows {
    fn spacers(&self, lines: Range<usize>, _: &App) -> Vec<Spacer> {
        self.0
            .iter()
            .filter(|spacer| lines.contains(&spacer.row) && spacer.rows > 0)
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

/// A provider that tints nothing, for a new collection.
pub(super) fn empty() -> Rc<dyn LineDecorationProvider> {
    Rc::new(TintedRows {
        rows: 0..0,
        removed: false,
    })
}

/// Gives `editor` the rows of `inline` when they changed since the last call.
pub(super) fn sync(inline: &mut InlineEdit, editor: &Entity<EditorState>, cx: &mut App) {
    let (layout, tint) = {
        let state = editor.read(cx);
        let text = state.text();
        let line_height = state
            .line_height()
            .map_or(inline.fallback_line_height, f32::from);
        let rows = prompt_rows(line_height, inline.ui_scale, inline.note.is_some());
        let first_row = inline.target.first_row(text);
        let diff = match &inline.phase {
            Phase::Proposal(proposal) => Some(&proposal.diff),
            Phase::Prompt | Phase::Working { .. } => None,
        };
        let layout = BlockLayout::new(first_row, rows, diff);
        let tint = if diff.is_some() {
            TintedRows {
                rows: layout.removed_rows.clone(),
                removed: true,
            }
        } else {
            TintedRows {
                rows: first_row..inline.target.last_row(text) + 1,
                removed: false,
            }
        };
        (layout, tint)
    };
    let rows = EditorRows { layout, tint };
    let previous = inline.rows.replace(rows.clone());
    if previous.as_ref().is_none_or(|p| p.tint != rows.tint) {
        inline
            .decorations
            .set_provider(Rc::new(rows.tint.clone()), cx);
    }
    if previous.is_none_or(|p| p.layout != rows.layout) {
        let spacers: Rc<dyn SpacerProvider> = Rc::new(BlankRows(rows.layout.spacers()));
        editor.update(cx, |state, cx| state.set_spacer_provider(Some(spacers), cx));
    }
}
