//! Detected buffer URLs: underlined, hover tip with shortcut, Cmd/Ctrl-clickable.

use std::ops::Range;
use std::rc::Rc;

use crate::symbol_navigation::lsp_range_for_bytes;
use creso_core::{
    DetectedUrl, MAX_URL_DECORATIONS, MAX_URL_SCAN_BYTES, find_urls_capped, url_at_offset_in_line,
};
use creso_kit::base::input::pointer_modifiers;
use creso_kit::component::ActiveTheme;
use creso_kit::component::input::{EditorState, InputHitArea, Rope, RopeExt as _, TextDecoration};
use creso_kit::component::tooltip::Tooltip;
use creso_kit::{
    AnyTooltip, AnyView, App, AppContext as _, Bounds, Context, CursorStyle, Entity,
    HighlightStyle, HitboxBehavior, IntoElement, MouseDownEvent, MouseMoveEvent,
    ParentElement as _, Pixels, Point, Render, Styled, UnderlineStyle, Window, canvas, div, point,
    px,
};
use lsp_types::{
    Hover, HoverContents, LocationLink, MarkupContent, MarkupKind, Position, Range as LspRange,
};
use tracing::debug;

/// Platform label for the modifier-click that opens a link.
#[must_use]
pub(crate) fn open_link_shortcut_label(cx: &App) -> &'static str {
    if cx.platform_info().is_mac() {
        tr!("app.editor_urls.click")
    } else {
        tr!("app.editor_urls.ctrl_click")
    }
}

/// Longest line scanned for a link on every mouse move; longer lines wait for the delayed hover.
const MAX_IMMEDIATE_URL_LINE_BYTES: usize = 4096;

fn detected_url_at(text: &Rope, offset: usize) -> Option<DetectedUrl> {
    detected_url_at_capped(text, offset, usize::MAX)
}

/// Finds the URL at `offset` unless its line is longer than `max_line_bytes`.
fn detected_url_at_capped(
    text: &Rope,
    offset: usize,
    max_line_bytes: usize,
) -> Option<DetectedUrl> {
    let offset = offset.min(text.len());
    let point = text.offset_to_point(offset);
    let line_start = text.line_start_offset(point.row);
    let line_end = text.line_end_offset(point.row).min(text.len());
    if line_end.saturating_sub(line_start) > max_line_bytes {
        return None;
    }
    let line = text.slice(line_start..line_end).to_string();
    url_at_offset_in_line(&line, line_start, offset)
}

/// Resolves an external definition at a byte offset in the editor buffer.
#[must_use]
pub(crate) fn url_definition_at(text: &Rope, offset: usize) -> Option<LocationLink> {
    url_link(text, &detected_url_at(text, offset)?)
}

/// The link a click on `detected` opens, or `None` when its address is not a valid URL.
fn url_link(text: &Rope, detected: &DetectedUrl) -> Option<LocationLink> {
    let Ok(target_uri) = detected.open_url.parse() else {
        debug!(url = %detected.open_url, "skipping unparseable editor URL");
        return None;
    };
    let origin = lsp_range_for_bytes(text, &detected.range);
    Some(LocationLink {
        origin_selection_range: Some(origin),
        target_uri,
        target_range: LspRange::new(Position::new(0, 0), Position::new(0, 0)),
        target_selection_range: LspRange::new(Position::new(0, 0), Position::new(0, 0)),
    })
}

fn url_hover(range: LspRange, shortcut: &str) -> Hover {
    Hover {
        contents: HoverContents::Markup(MarkupContent {
            kind: MarkupKind::PlainText,
            value: tr!("app.editor_urls.open", shortcut),
        }),
        range: Some(range),
    }
}

/// Returns URL hover tooltip at `offset`, if a URL is under the pointer.
#[must_use]
pub(crate) fn url_hover_at(text: &Rope, offset: usize, cx: &App) -> Option<Hover> {
    let detected = detected_url_at(text, offset)?;
    // The tip must not promise a click that does nothing.
    url_definition_hover(&url_link(text, &detected)?, open_link_shortcut_label(cx))
}

/// Returns the URL hover at `offset` for the editor to show without its mouse delay.
///
/// Runs on every mouse move, so lines longer than [`MAX_IMMEDIATE_URL_LINE_BYTES`] are left to
/// the delayed [`url_hover_at`].
#[must_use]
pub(crate) fn immediate_url_hover_at(text: &Rope, offset: usize, cx: &App) -> Option<Hover> {
    let detected = detected_url_at_capped(text, offset, MAX_IMMEDIATE_URL_LINE_BYTES)?;
    // The tip must not promise a click that does nothing.
    url_definition_hover(&url_link(text, &detected)?, open_link_shortcut_label(cx))
}

/// Builds the compact hint from a resolved web link during Cmd/Ctrl-hover.
pub(crate) fn url_definition_hover(location: &LocationLink, shortcut: &str) -> Option<Hover> {
    let scheme = location.target_uri.scheme()?.as_str();
    if !matches!(scheme, "http" | "https") {
        return None;
    }
    Some(url_hover(location.origin_selection_range?, shortcut))
}

pub(crate) fn url_hover_label(hover: &Hover) -> Option<&str> {
    let HoverContents::Markup(MarkupContent {
        kind: MarkupKind::PlainText,
        value,
    }) = &hover.contents
    else {
        return None;
    };
    Some(value)
}

fn pointer_over_hover(editor: &EditorState, position: Point<Pixels>) -> bool {
    editor.hover_tooltip().is_some_and(|hover| {
        editor.input_bounds().contains(&position)
            && editor.hit_test(position).is_some_and(|hit| {
                !hit.spacer
                    && matches!(hit.area, InputHitArea::Text { offset, .. } if hover.symbol_range.contains(&offset))
            })
    })
}

/// Where the link tooltip sits and on which side of `anchor` it opens.
#[derive(Clone, Copy, Debug, PartialEq)]
struct UrlTooltipPlacement {
    anchor: Point<Pixels>,
    above: bool,
}

/// Places the link tooltip right above the start of the link when that is on screen.
///
/// Anchoring to the link instead of the pointer keeps the tip still. The pane is redrawn at
/// unrelated moments (caret blink, syntax updates), and a pointer anchor made the tip jump to
/// wherever the mouse happened to be then, trailing it in steps. A link too close to the top of
/// the window gets its tip below instead; a tip is about as tall as two text lines at most.
fn url_tooltip_placement(
    link_start: Option<Bounds<Pixels>>,
    viewport: Bounds<Pixels>,
    pointer: Point<Pixels>,
) -> UrlTooltipPlacement {
    let visible = link_start.filter(|link| {
        (viewport.left()..viewport.right()).contains(&link.left())
            && link.bottom() > viewport.top()
            && link.top() < viewport.bottom()
    });
    match visible {
        Some(link) if link.top() >= link.size.height * 2. => UrlTooltipPlacement {
            anchor: link.origin,
            above: true,
        },
        Some(link) => UrlTooltipPlacement {
            anchor: link.bottom_left(),
            above: false,
        },
        None => UrlTooltipPlacement {
            anchor: pointer,
            above: pointer.y >= px(40.),
        },
    }
}

/// The link tooltip, opening above or below the point GPUI places it at.
///
/// GPUI always lays a tooltip out to the bottom right of its position. Above the link, the root
/// is zero high and its content hangs upwards from it, so no measuring is needed.
struct UrlTooltip {
    popup: AnyView,
    above: bool,
}

impl Render for UrlTooltip {
    fn render(&mut self, _: &mut Window, _: &mut Context<'_, Self>) -> impl IntoElement {
        let gap = px(2.);
        let popup = div().flex_none().child(self.popup.clone());
        if self.above {
            div()
                .h(px(0.))
                .flex()
                .flex_col()
                .justify_end()
                .child(popup.mb(gap))
        } else {
            div().pt(gap).child(popup)
        }
    }
}

/// Presents the editor's delayed link hover through GPUI's compact tooltip layer.
pub(crate) fn render_url_hover_tooltip(editor: Entity<EditorState>) -> impl IntoElement {
    canvas(
        move |_, window, cx| {
            let state = editor.read(cx);
            let hover = state.hover_tooltip()?;
            let position = window.mouse_position();
            if pointer_over_hover(state, position)
                && let Some(label) = url_hover_label(&hover.hover)
            {
                let start = hover.symbol_range.start;
                let placement = url_tooltip_placement(
                    state.range_to_bounds(&(start..start)),
                    state.input_bounds(),
                    position,
                );
                // The component's 12 px margin put the tip far from the link.
                let popup = Tooltip::new(label.to_owned()).m_0().build(window, cx);
                let view = cx
                    .new(|_| UrlTooltip {
                        popup,
                        above: placement.above,
                    })
                    .into();
                let editor = editor.downgrade();
                window.set_tooltip(AnyTooltip {
                    view,
                    // GPUI draws the tooltip 1 px right of and below this point.
                    mouse_position: placement.anchor - point(px(1.), px(1.)),
                    check_visible_and_update: Rc::new(move |_, window, cx| {
                        editor.upgrade().is_some_and(|editor| {
                            pointer_over_hover(editor.read(cx), window.mouse_position())
                        })
                    }),
                });
            }
            Some(editor)
        },
        |_, editor, window, _| {
            let Some(editor) = editor else {
                return;
            };
            window.on_mouse_event({
                let editor = editor.clone();
                move |event: &MouseMoveEvent, phase, _, cx| {
                    // Clear before the editor requests a hover at the new location.
                    if phase.capture()
                        && editor.read(cx).hover_tooltip().is_some()
                        && !pointer_over_hover(editor.read(cx), event.position)
                    {
                        editor.update(cx, EditorState::clear_hover_state);
                    }
                }
            });
            window.on_mouse_event(move |_: &MouseDownEvent, phase, _, cx| {
                if phase.capture() && editor.read(cx).hover_tooltip().is_some() {
                    editor.update(cx, EditorState::clear_hover_state);
                }
            });
        },
    )
    .absolute()
    .inset_0()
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

/// Byte ranges of the URLs in `text` (bounded for large buffers). Meant for the background
/// executor; turn them into decorations with [`url_decorations_from_ranges`].
#[must_use]
pub(crate) fn url_ranges(text: &str) -> Vec<Range<usize>> {
    if text.len() > MAX_URL_SCAN_BYTES {
        return Vec::new();
    }
    find_urls_capped(text, MAX_URL_DECORATIONS)
        .into_iter()
        .map(|url| url.range)
        .collect()
}

/// While Cmd/Ctrl is held, turns the pointer into a hand over each URL range.
pub(crate) fn paint_url_link_cursors(
    editor: &EditorState,
    url_ranges: &[Range<usize>],
    overlay_bounds: Bounds<Pixels>,
    window: &mut Window,
    cx: &App,
) {
    // An inactive window (the browser came to the front) gets no modifier updates.
    let modifiers = pointer_modifiers(window.modifiers(), window);
    let secondary_held = if cx.platform_info().is_mac() {
        modifiers.platform
    } else {
        modifiers.control
    };
    if !secondary_held || modifiers.alt || url_ranges.is_empty() {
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
mod tests;
