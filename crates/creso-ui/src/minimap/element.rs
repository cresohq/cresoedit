//! The minimap element: one cached image, the markers, the selection, and the viewport
//! rectangle, plus click, drag, and wheel handling that scroll the editor.

use std::rc::Rc;
use std::sync::Arc;

use creso_core::DocumentId;
use creso_kit::component::ActiveTheme as _;
use creso_kit::component::input::{BufferPoint, DisplayPoint, EditorState, RopeExt as _};
use creso_kit::{
    AnyElement, App, Bounds, Corners, DispatchPhase, Entity, Hitbox, HitboxBehavior, Hsla,
    IntoElement as _, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    ParentElement as _, Pixels, RenderImage, ScrollEvent, Styled as _, Window, canvas, div, fill,
    point, px, size,
};
use num_traits::ToPrimitive as _;

use super::layout::{COLUMN_WIDTH, Drag, MinimapLayout, Span, grab_offset, scroll_for_top_row};
use super::markers::{self, MarkerKey, MarkerKind, MinimapMarker};
use super::refresh::{RefreshSource, rgba8};
use super::{Minimap, StyleKey, Target, has_retired_images};
use crate::workspace::CresoWorkspace;

/// Width of the Git and search-hit lanes at the left and right edges.
const LANE_WIDTH: f32 = 2.0;

/// Everything one frame paints, gathered in prepaint.
struct MinimapFrame {
    minimap: Minimap,
    editor: Entity<EditorState>,
    layout: MinimapLayout,
    picture: Option<Arc<RenderImage>>,
    viewport: Span,
    actual_top: f32,
    selection: Option<Span>,
    markers: Rc<[MinimapMarker]>,
    hitbox: Hitbox,
}

/// The minimap column for `doc_id`, or `None` when it is off or the file is in large-file
/// mode.
pub(crate) fn render_minimap(
    workspace: &CresoWorkspace,
    doc_id: DocumentId,
    cx: &crate::workspace::render_cx::RenderCx<'_>,
) -> Option<AnyElement> {
    if !workspace.config.minimap {
        return None;
    }
    let slot = workspace.editors.get(&doc_id)?;
    if slot.state.read(cx).text().len() > creso_core::MAX_SYNTAX_HIGHLIGHT_BYTES {
        return None;
    }
    let source = RefreshSource {
        workspace: cx.weak_entity(),
        editor: slot.state.downgrade(),
        doc_id,
    };
    if slot.minimap.is_large_file() {
        slot.minimap.recheck_large_file(&source, slot.revision, cx);
        return None;
    }
    let tab_size = u16::try_from(workspace.config.tab_size).unwrap_or(4);
    Some(
        div()
            .flex_shrink_0()
            .h_full()
            .w(px(workspace.config.minimap_width))
            .bg(editor_background(cx.theme()))
            .child(
                canvas(
                    move |bounds, window, cx| prepaint(&source, tab_size, bounds, window, cx),
                    |bounds, frame, window, cx| {
                        if let Some(frame) = frame {
                            paint(bounds, &frame, window, cx);
                        }
                    },
                )
                .size_full(),
            )
            .into_any_element(),
    )
}

fn prepaint(
    source: &RefreshSource,
    tab_size: u16,
    bounds: Bounds<Pixels>,
    window: &mut Window,
    cx: &App,
) -> Option<MinimapFrame> {
    let workspace = source.workspace.upgrade()?;
    let ws = workspace.read(cx);
    let slot = ws.editors.get(&source.doc_id)?;
    let minimap = slot.minimap.clone();
    let editor_entity = slot.state.clone();
    let revision = slot.revision;
    let editor = editor_entity.read(cx);
    let text = editor.text();
    let layout = MinimapLayout::new(text.lines_len(), f32::from(bounds.size.height));

    let theme = cx.theme();
    let scale = window.scale_factor();
    let target = Target {
        revision,
        style: StyleKey {
            syntax: Arc::as_ptr(&theme.highlight_theme).addr(),
            foreground: rgba8(theme.foreground),
            background: rgba8(editor_background(theme)),
            tab_size,
        },
        width: device_pixels(f32::from(bounds.size.width) * scale),
        height: device_pixels(layout.content_height * scale),
        row_height: layout.row_height * scale,
        column_width: COLUMN_WIDTH * scale,
    };
    let (viewport, actual_top) = layout.viewport_for(editor);
    let selection = selection_span(editor, &layout);
    let markers = cached_markers(&minimap, editor, revision, &layout);
    let picture = {
        let mut state = minimap.0.borrow_mut();
        state.target = Some(target);
        state
            .picture
            .as_ref()
            .map(|picture| Arc::clone(&picture.image))
    };
    minimap.ensure_fresh(source, cx);
    let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
    Some(MinimapFrame {
        minimap,
        editor: editor_entity,
        layout,
        picture,
        viewport,
        actual_top,
        selection,
        markers,
        hitbox,
    })
}

fn paint(bounds: Bounds<Pixels>, frame: &MinimapFrame, window: &mut Window, cx: &mut App) {
    if has_retired_images() {
        // Outside the window update, so the pictures leave every window's atlas.
        cx.defer(super::drop_retired_images);
    }
    let theme = cx.theme();
    let origin = bounds.origin;
    let width = f32::from(bounds.size.width);
    let band = |span: Span, x: f32, w: f32| {
        Bounds::new(
            point(origin.x + px(x), origin.y + px(span.top)),
            size(px(w), px(span.height)),
        )
    };
    if let Some(image) = frame.picture.clone() {
        let image_bounds = band(
            Span {
                top: 0.0,
                height: frame.layout.content_height,
            },
            0.0,
            width,
        );
        let _ = window.paint_image(
            image_bounds,
            image_bounds,
            Corners::default(),
            image,
            0,
            false,
        );
    }
    if let Some(selection) = frame.selection {
        window.paint_quad(fill(
            band(selection, 0.0, width),
            theme.selection.opacity(0.6),
        ));
    }
    for marker in frame.markers.iter() {
        let (x, color) = marker_lane(marker.kind, width, theme);
        window.paint_quad(fill(band(marker.span, x, LANE_WIDTH), color));
    }
    window.paint_quad(fill(
        band(frame.viewport, 0.0, width),
        theme.foreground.opacity(0.1),
    ));
    register_mouse_handlers(bounds, frame, window);
}

/// Left lane for Git changes, right lane for search hits.
fn marker_lane(kind: MarkerKind, width: f32, theme: &creso_kit::component::Theme) -> (f32, Hsla) {
    match kind {
        MarkerKind::Added => (0.0, theme.success),
        MarkerKind::Modified => (0.0, theme.info),
        MarkerKind::Deleted => (0.0, theme.danger),
        MarkerKind::SearchHit => ((width - LANE_WIDTH).max(0.0), theme.warning),
    }
}

fn register_mouse_handlers(bounds: Bounds<Pixels>, frame: &MinimapFrame, window: &mut Window) {
    let top = bounds.origin.y;
    let layout = frame.layout;
    let viewport = frame.viewport;
    let actual_top = frame.actual_top;
    window.on_mouse_event({
        let (minimap, editor, hitbox) = (
            frame.minimap.clone(),
            frame.editor.clone(),
            frame.hitbox.clone(),
        );
        move |event: &MouseDownEvent, phase, window, cx| {
            if phase != DispatchPhase::Bubble
                || event.button != MouseButton::Left
                || !hitbox.is_hovered(window)
            {
                return;
            }
            let y = f32::from(event.position.y - top);
            let grab = grab_offset(viewport, y, actual_top);
            minimap.0.borrow_mut().drag = Some(Drag {
                grab,
                origin: viewport
                    .contains(y)
                    .then(|| (y, editor.read(cx).scroll_y_f64())),
            });
            if !viewport.contains(y) {
                scroll_editor_to(&editor, &layout, y - grab, cx);
            }
        }
    });
    window.on_mouse_event({
        let (minimap, editor) = (frame.minimap.clone(), frame.editor.clone());
        move |event: &MouseMoveEvent, phase, _, cx| {
            let grab = minimap.0.borrow().drag;
            let Some(drag) = grab.filter(|_| phase == DispatchPhase::Bubble) else {
                return;
            };
            if event.pressed_button != Some(MouseButton::Left) {
                minimap.0.borrow_mut().drag = None;
                return;
            }
            let y = f32::from(event.position.y - top);
            if let Some(scroll) = drag.original_scroll(y) {
                if (editor.read(cx).scroll_y_f64() - scroll).abs() > f64::EPSILON {
                    editor.update(cx, |editor, cx| editor.set_scroll_y_f64(scroll, cx));
                }
            } else {
                scroll_editor_to(&editor, &layout, y - drag.grab, cx);
            }
        }
    });
    window.on_mouse_event({
        let minimap = frame.minimap.clone();
        move |_: &MouseUpEvent, phase, _, _| {
            if phase == DispatchPhase::Bubble {
                minimap.0.borrow_mut().drag = None;
            }
        }
    });
    window.on_mouse_event({
        let (editor, hitbox) = (frame.editor.clone(), frame.hitbox.clone());
        move |event: &ScrollEvent, phase, window, cx| {
            if phase != DispatchPhase::Bubble || !hitbox.is_hovered(window) {
                return;
            }
            editor.update(cx, |editor, cx| {
                let line_height = editor.line_height().unwrap_or(px(16.0));
                let delta = f64::from(f32::from(event.delta.pixel_delta(line_height).y));
                editor.scroll_by_y_f64(delta, cx);
            });
            cx.stop_propagation();
        }
    });
}

/// Scrolls the editor so the line at minimap `y` is at the top of the viewport.
fn scroll_editor_to(editor: &Entity<EditorState>, layout: &MinimapLayout, y: f32, cx: &mut App) {
    let line = layout.line_at(y);
    editor.update(cx, |editor, cx| {
        let Some(line_height) = editor.line_height() else {
            return;
        };
        let whole = line.floor();
        let row = editor
            .display_map()
            .buffer_pos_to_display_pos(BufferPoint::new(whole.to_usize().unwrap_or(0), 0))
            .row;
        let row = row.to_f64().unwrap_or(0.0) + (line - whole);
        editor.set_scroll_y_f64(
            scroll_for_top_row(row, f64::from(f32::from(line_height))),
            cx,
        );
    });
}

impl MinimapLayout {
    /// The viewport rectangle for what `editor` shows, in buffer lines (folds and soft wrap
    /// mapped back through the display map).
    fn viewport_for(&self, editor: &EditorState) -> (Span, f32) {
        let line_height = editor
            .line_height()
            .map_or(0.0, |h| f64::from(f32::from(h)));
        if line_height <= 0.0 {
            return (self.viewport(0.0, 0.0), 0.0);
        }
        let first = -editor.scroll_y_f64() / line_height;
        let visible = f64::from(f32::from(editor.input_bounds().size.height)) / line_height;
        let to_line = |row: f64| {
            let whole = row.max(0.0).floor();
            let point = editor
                .display_map()
                .display_pos_to_buffer_pos(DisplayPoint::new(whole.to_usize().unwrap_or(0), 0));
            point.line.to_f64().unwrap_or(0.0) + (row - whole)
        };
        let first_line = to_line(first);
        let top = (first_line * f64::from(self.row_height))
            .to_f32()
            .unwrap_or_default();
        (self.viewport(first_line, to_line(first + visible)), top)
    }
}

/// The band of lines covered by a non-empty selection.
fn selection_span(editor: &EditorState, layout: &MinimapLayout) -> Option<Span> {
    let range = editor.selected_range();
    if range.is_empty() {
        return None;
    }
    let (first, last) = markers::byte_range_lines(editor.text(), &range);
    Some(layout.marker(first, last))
}

/// Git and search markers, rebuilt only when their inputs change.
fn cached_markers(
    minimap: &Minimap,
    editor: &EditorState,
    revision: u64,
    layout: &MinimapLayout,
) -> Rc<[MinimapMarker]> {
    let session = editor.search_session();
    let hits = session
        .is_active()
        .then(|| session.matcher.matched_ranges());
    let mut state = minimap.0.borrow_mut();
    let key = MarkerKey {
        revision,
        git_generation: state.git_generation,
        search: hits.clone().map(markers::SharedHits),
        layout: *layout,
    };
    if let Some((cached_key, markers)) = &state.markers
        && *cached_key == key
    {
        return Rc::clone(markers);
    }
    let text = editor.text();
    let git = state.git_marks.iter().map(|(kind, range)| {
        let (first, last) = markers::byte_range_lines(text, range);
        (markers::git_kind(*kind), first, last)
    });
    let search = hits.iter().flat_map(|hits| hits.iter()).map(|range| {
        let (first, last) = markers::byte_range_lines(text, range);
        (MarkerKind::SearchHit, first, last)
    });
    let built: Rc<[MinimapMarker]> = markers::build_markers(layout, git.chain(search)).into();
    state.markers = Some((key, Rc::clone(&built)));
    built
}

/// The editor's background: the syntax theme's, or the window background.
fn editor_background(theme: &creso_kit::component::Theme) -> Hsla {
    theme
        .highlight_theme
        .style
        .editor_background
        .unwrap_or(theme.background)
}

fn device_pixels(value: f32) -> u32 {
    value.ceil().max(1.0).to_u32().unwrap_or(1)
}
