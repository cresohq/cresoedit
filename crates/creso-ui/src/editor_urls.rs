//! Detected buffer URLs: underlined, hover tip with shortcut, Cmd/Ctrl-clickable.

use std::ops::Range;

use creso_core::{
    DetectedUrl, MAX_URL_DECORATIONS, MAX_URL_SCAN_BYTES, find_urls_capped, url_at_offset_in_line,
};
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::input::{EditorState, Rope, RopeExt as _, TextDecoration};
use gpui_kit::{
    App, Bounds, CursorStyle, HighlightStyle, HitboxBehavior, Pixels, UnderlineStyle, Window, px,
};
use lsp_types::{
    Hover, HoverContents, LocationLink, MarkupContent, MarkupKind, Position, Range as LspRange,
};
use tracing::debug;

/// Platform label for the modifier-click that opens a link.
#[must_use]
pub(crate) fn open_link_shortcut_label(cx: &App) -> &'static str {
    if cx.platform_info().is_mac() {
        "⌘Click"
    } else {
        "Ctrl+Click"
    }
}

fn detected_url_at(text: &Rope, offset: usize) -> Option<DetectedUrl> {
    let offset = offset.min(text.len());
    let point = text.offset_to_point(offset);
    let line_start = text.line_start_offset(point.row);
    let line_end = text.line_end_offset(point.row);
    let line = text.slice(line_start..line_end.min(text.len())).to_string();
    url_at_offset_in_line(&line, line_start, offset)
}

fn lsp_range_for_bytes(text: &Rope, range: &Range<usize>) -> LspRange {
    LspRange::new(
        text.offset_to_position(range.start),
        text.offset_to_position(range.end),
    )
}

fn definitions_for_detected(text: &Rope, detected: &DetectedUrl) -> Vec<LocationLink> {
    let Ok(target_uri) = detected.open_url.parse() else {
        debug!(url = %detected.open_url, "skipping unparseable editor URL");
        return Vec::new();
    };
    let origin = lsp_range_for_bytes(text, &detected.range);
    vec![LocationLink {
        origin_selection_range: Some(origin),
        target_uri,
        target_range: LspRange::new(Position::new(0, 0), Position::new(0, 0)),
        target_selection_range: LspRange::new(Position::new(0, 0), Position::new(0, 0)),
    }]
}

fn hover_for_detected(text: &Rope, detected: &DetectedUrl, shortcut: &str) -> Hover {
    Hover {
        contents: HoverContents::Markup(MarkupContent {
            kind: MarkupKind::Markdown,
            value: format!("**{shortcut}** Open"),
        }),
        range: Some(lsp_range_for_bytes(text, &detected.range)),
    }
}

/// Returns URL definition links at `offset`, or an empty list if no URL is there.
#[must_use]
pub(crate) fn url_definitions_at(text: &Rope, offset: usize) -> Vec<LocationLink> {
    detected_url_at(text, offset).map_or_else(Vec::new, |detected| {
        definitions_for_detected(text, &detected)
    })
}

/// Returns URL hover tooltip at `offset`, if a URL is under the pointer.
#[must_use]
pub(crate) fn url_hover_at(text: &Rope, offset: usize, cx: &App) -> Option<Hover> {
    detected_url_at(text, offset)
        .map(|detected| hover_for_detected(text, &detected, open_link_shortcut_label(cx)))
}

/// Returns the normalized URL under the editor caret, if one is detected.
#[must_use]
pub(crate) fn url_under_editor_cursor(editor: &EditorState) -> Option<String> {
    detected_url_at(editor.text(), editor.cursor()).map(|detected| detected.open_url)
}

/// Returns the visible buffer byte range for `editor`, or `None` before initial layout.
#[must_use]
pub(crate) fn visible_editor_byte_range(editor: &EditorState) -> Option<Range<usize>> {
    let rows = editor.visible_row_range()?;
    if rows.is_empty() {
        return Some(0..0);
    }
    let text = editor.text();
    let start = text.line_start_offset(rows.start);
    let end = text.line_end_offset(rows.end.saturating_sub(1));
    Some(start..end)
}

/// Returns the subslice of sorted non-overlapping `items` that may intersect `visible`.
#[must_use]
pub(crate) fn visible_sorted_slice<'a, T>(
    items: &'a [T],
    visible: &Range<usize>,
    range_of: impl Fn(&T) -> &Range<usize>,
) -> &'a [T] {
    if items.is_empty() || visible.is_empty() {
        return &[];
    }
    let first = items.partition_point(|item| range_of(item).end <= visible.start);
    let rest = items.get(first..).unwrap_or(&[]);
    let count = rest.partition_point(|item| range_of(item).start < visible.end);
    rest.get(..count).unwrap_or(&[])
}

/// Returns only the sorted `items` intersecting the editor's currently laid-out viewport.
#[must_use]
pub(crate) fn visible_editor_slice<'a, T>(
    editor: &EditorState,
    items: &'a [T],
    range_of: impl Fn(&T) -> &Range<usize>,
) -> &'a [T] {
    visible_editor_byte_range(editor).map_or(items, |visible| {
        visible_sorted_slice(items, &visible, range_of)
    })
}

/// Builds underline decorations for pre-scanned URL byte ranges (computed off the UI thread).
#[must_use]
pub(crate) fn url_decorations_from_ranges(
    ranges: Vec<Range<usize>>,
    cx: &App,
) -> Vec<TextDecoration> {
    let style = HighlightStyle {
        color: Some(cx.theme().link),
        underline: Some(UnderlineStyle {
            thickness: px(1.0),
            ..UnderlineStyle::default()
        }),
        ..HighlightStyle::default()
    };
    ranges
        .into_iter()
        .map(|range| TextDecoration::new(range, style))
        .collect()
}

/// Builds underline decorations for detected URLs in `text` (bounded for large buffers).
#[must_use]
pub(crate) fn url_text_decorations(text: &str, cx: &App) -> Vec<TextDecoration> {
    if text.len() > MAX_URL_SCAN_BYTES {
        return Vec::new();
    }
    let ranges = find_urls_capped(text, MAX_URL_DECORATIONS)
        .into_iter()
        .map(|url| url.range)
        .collect();
    url_decorations_from_ranges(ranges, cx)
}

/// While Cmd/Ctrl is held, turns the pointer into a hand over each URL range.
pub(crate) fn paint_url_link_cursors(
    editor: &EditorState,
    url_ranges: &[Range<usize>],
    overlay_bounds: Bounds<Pixels>,
    window: &mut Window,
    cx: &App,
) {
    let secondary_held = if open_link_shortcut_label(cx) == "⌘Click" {
        window.modifiers().platform
    } else {
        window.modifiers().control
    };
    if !secondary_held || window.modifiers().alt || url_ranges.is_empty() {
        return;
    }
    let viewport = overlay_bounds.intersect(&editor.input_bounds());
    if viewport.size.width <= px(0.0) || viewport.size.height <= px(0.0) {
        return;
    }
    for range in visible_editor_slice(editor, url_ranges, |range| range) {
        let Some(bounds) = editor.range_to_bounds(range) else {
            continue;
        };
        let hit = bounds.intersect(&viewport);
        if hit.size.width <= px(0.0) || hit.size.height <= px(0.0) {
            continue;
        }
        let hitbox = window.insert_hitbox(hit, HitboxBehavior::Normal);
        window.set_cursor_style(CursorStyle::PointingHand, &hitbox);
    }
}

#[cfg(test)]
mod tests {
    use std::error::Error;

    use super::{definitions_for_detected, detected_url_at, hover_for_detected};
    use creso_core::find_urls;
    use gpui_kit::component::input::Rope;
    use lsp_types::HoverContents;

    #[test]
    fn builds_external_location_for_bare_url() -> Result<(), Box<dyn Error>> {
        let rope = Rope::from("open https://example.com/docs now");
        let offset = rope
            .to_string()
            .find("example")
            .ok_or_else(|| "missing example fixture offset".to_owned())?;
        let detected = detected_url_at(&rope, offset).ok_or_else(|| "expected url".to_owned())?;
        let links = definitions_for_detected(&rope, &detected);
        assert_eq!(links.len(), 1);
        let link = links
            .first()
            .ok_or_else(|| "expected location link".to_owned())?;
        assert_eq!(link.target_uri.to_string(), "https://example.com/docs");
        Ok(())
    }

    #[test]
    fn hover_is_shortcut_plus_open() -> Result<(), Box<dyn Error>> {
        let rope = Rope::from("see https://example.com/x");
        let offset = rope
            .to_string()
            .find("example")
            .ok_or_else(|| "missing example fixture offset".to_owned())?;
        let detected = detected_url_at(&rope, offset).ok_or_else(|| "expected url".to_owned())?;
        let hover = hover_for_detected(&rope, &detected, "⌘Click");
        let HoverContents::Markup(markup) = hover.contents else {
            return Err("expected markup hover".into());
        };
        assert_eq!(markup.value, "**⌘Click** Open");
        Ok(())
    }

    #[test]
    fn finds_urls_for_decorations() {
        let urls = find_urls("see https://a.test and www.b.test");
        assert_eq!(urls.len(), 2);
    }

    #[test]
    fn visible_sorted_slice_culls_outside_viewport_bytes() {
        let ranges = vec![0..5, 10..20, 25..35, 50..60, 80..90];
        let visible = super::visible_sorted_slice(&ranges, &(15..55), |r| r);
        assert_eq!(visible, &[10..20, 25..35, 50..60]);
        assert_eq!(
            super::visible_sorted_slice(&ranges, &(60..80), |r| r),
            &[] as &[std::ops::Range<usize>]
        );
        assert_eq!(
            super::visible_sorted_slice(&ranges, &(100..200), |r| r),
            &[] as &[std::ops::Range<usize>]
        );
    }
}
