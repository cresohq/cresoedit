//! What the editor asks for while it lays out the visible rows: gutter icons and inline hints.
//! Both read only the shared model and its text, never the workspace, so they cost nothing
//! outside the viewport and record no dependency on other views.

use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;

use creso_core::Rope;
use creso_extension_api::language::decorations::HintSide;
use creso_extensions::language_tools::{
    DecorationKind, DocumentDecorations, GutterItem, HintItem, ItemData,
};
use creso_kit::App;
use creso_kit::base::input::{InlineHint, InlineHintProvider, InlineHintSide};
use creso_kit::component::ActiveTheme as _;
use creso_kit::component::input::{LineDecoration, LineDecorationProvider, RopeExt as _};

use super::{icon_path, tone_color};

/// The model and the text it belongs to, shared with the editor's providers.
pub(crate) struct Shared {
    pub(crate) model: DocumentDecorations,
    pub(crate) text: Rope,
}

/// Gutter icons of the visible rows.
pub(super) struct GutterIcons(pub(super) Rc<RefCell<Shared>>);

impl LineDecorationProvider for GutterIcons {
    fn line_decorations(&self, rows: Range<usize>, cx: &App) -> Vec<LineDecoration> {
        let Ok(shared) = self.0.try_borrow() else {
            return Vec::new();
        };
        let theme = cx.theme();
        gutter_rows(&shared.model, &shared.text, rows)
            .into_iter()
            .map(|(row, item, _)| {
                LineDecoration::new(row)
                    .with_gutter_icon(icon_path(item.icon), tone_color(item.tone, theme))
            })
            .collect()
    }

    fn has_gutter_icons(&self) -> bool {
        self.0.try_borrow().is_ok_and(|shared| {
            shared
                .model
                .sets()
                .iter()
                .any(|set| set.kind == DecorationKind::Gutter)
        })
    }
}

/// Inline hints of the visible lines.
pub(super) struct Hints(pub(super) Rc<RefCell<Shared>>);

impl InlineHintProvider for Hints {
    fn inline_hints(&self, range: Range<usize>, cx: &App) -> Vec<InlineHint> {
        let Ok(shared) = self.0.try_borrow() else {
            return Vec::new();
        };
        let theme = cx.theme();
        hint_list(&shared.model, range)
            .into_iter()
            .map(|(offset, hint, serial)| {
                let side = match hint.side {
                    HintSide::Before => InlineHintSide::Before,
                    HintSide::After => InlineHintSide::After,
                };
                let color = tone_color(hint.tone, theme);
                InlineHint::new(offset, hint.text.clone(), side, color)
                    .with_background(color.opacity(0.1))
                    .with_id(serial)
            })
            .collect()
    }
}

/// The first gutter icon of each row in `rows`, with its serial, in row order.
pub(crate) fn gutter_rows<'a>(
    model: &'a DocumentDecorations,
    text: &Rope,
    rows: Range<usize>,
) -> Vec<(usize, &'a GutterItem, u64)> {
    let lines = text.lines_len();
    if rows.start >= lines || rows.is_empty() {
        return Vec::new();
    }
    let start = text.line_start_offset(rows.start);
    let end = if rows.end >= lines {
        text.len()
    } else {
        text.line_start_offset(rows.end)
    };
    let mut found: Vec<(usize, &GutterItem, u64)> = model
        .within(DecorationKind::Gutter, start..end)
        .filter_map(|(_, item)| match &item.data {
            ItemData::Gutter(gutter) => Some((
                text.offset_to_point(item.range.start.min(text.len())).row,
                gutter,
                item.serial,
            )),
            _ => None,
        })
        .filter(|(row, _, _)| rows.contains(row))
        .collect();
    found.sort_by_key(|(row, _, _)| *row);
    found.dedup_by_key(|(row, _, _)| *row);
    found
}

/// Hints inside `range` sorted by offset; hints at one offset keep their order.
pub(crate) fn hint_list(
    model: &DocumentDecorations,
    range: Range<usize>,
) -> Vec<(usize, &HintItem, u64)> {
    let mut hints: Vec<(usize, &HintItem, u64)> = model
        .within(DecorationKind::InlineHint, range)
        .filter_map(|(_, item)| match &item.data {
            ItemData::Hint(hint) => Some((item.range.start, hint, item.serial)),
            _ => None,
        })
        .collect();
    hints.sort_by_key(|(offset, _, _)| *offset);
    hints
}
