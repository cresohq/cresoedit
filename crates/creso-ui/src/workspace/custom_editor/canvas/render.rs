//! The canvas tab's element tree: page placeholders, the tiles on screen, overlay shapes above
//! them, scroll thumbs, and the zoom controls.

use std::cell::Cell as StdCell;
use std::rc::Rc;

use creso_extensions::editors::Overlay;
use creso_kit::base::ElementExt as _;
use creso_kit::component::ActiveTheme as _;
use creso_kit::component::Sizable as _;
use creso_kit::component::button::{Button, ButtonVariants as _};
use creso_kit::{
    AnyElement, App, Bounds, Context, Div, Hsla, InteractiveElement as _, IntoElement, MouseButton,
    ObjectFit, ParentElement as _, PathBuilder, Pixels, Stateful, Styled as _, StyledImage as _,
    Window, canvas, div, fill, img, outline, point, px, size,
};

use super::super::view::CustomEditorView;
use super::layout::CanvasLayout;
use super::{CanvasState, Fit, plan};

/// A shape to paint, in viewport coordinates.
#[derive(Debug, Clone, Copy)]
enum Shape {
    Rect {
        rect: [f32; 4],
        color: Hsla,
        filled: bool,
    },
    Line {
        from: (f32, f32),
        to: (f32, f32),
        color: Hsla,
    },
}

/// A text label in viewport coordinates.
struct Label {
    at: (f32, f32),
    text: String,
    color: Hsla,
}

/// Overlay shapes and labels of `overlays` in viewport coordinates.
fn place_overlays(
    overlays: &[Overlay],
    layout: &CanvasLayout,
    scroll: (f32, f32),
    cx: &App,
) -> (Vec<Shape>, Vec<Label>) {
    let mut shapes = Vec::new();
    let mut labels = Vec::new();
    let to_view = |page: u32, x: f32, y: f32| {
        layout
            .to_content(page, x, y)
            .map(|(x, y)| (x - scroll.0, y - scroll.1))
    };
    for overlay in overlays {
        match overlay {
            Overlay::Rect {
                region,
                tone,
                filled,
            } => {
                let corners = to_view(region.page, region.x, region.y).zip(to_view(
                    region.page,
                    region.x + region.width,
                    region.y + region.height,
                ));
                if let Some(((x0, y0), (x1, y1))) = corners {
                    shapes.push(Shape::Rect {
                        rect: [x0, y0, x1 - x0, y1 - y0],
                        color: super::super::render::tone_color(*tone, cx),
                        filled: *filled,
                    });
                }
            }
            Overlay::Line {
                page,
                from,
                to,
                tone,
            } => {
                if let Some((from, to)) =
                    to_view(*page, from[0], from[1]).zip(to_view(*page, to[0], to[1]))
                {
                    let color = super::super::render::tone_color(*tone, cx);
                    shapes.push(Shape::Line { from, to, color });
                }
            }
            Overlay::Label {
                page,
                x,
                y,
                text,
                tone,
            } => {
                if let Some(at) = to_view(*page, *x, *y) {
                    labels.push(Label {
                        at,
                        text: text.clone(),
                        color: super::super::render::tone_color(*tone, cx),
                    });
                }
            }
            // Shapes of newer SDK versions are not drawn.
            _ => {}
        }
    }
    (shapes, labels)
}

fn paint_shapes(shapes: &[Shape], bounds: Bounds<Pixels>, window: &mut Window) {
    let at = |(x, y): (f32, f32)| bounds.origin + point(px(x), px(y));
    for shape in shapes {
        match *shape {
            Shape::Rect {
                rect: [x, y, w, h],
                color,
                filled,
            } => {
                let rect = Bounds {
                    origin: at((x.min(x + w), y.min(y + h))),
                    size: size(px(w.abs().max(1.0)), px(h.abs().max(1.0))),
                };
                if filled {
                    window.paint_quad(fill(rect, color.opacity(0.2)));
                }
                window.paint_quad(outline(rect, color, creso_kit::BorderStyle::default()));
            }
            Shape::Line { from, to, color } => {
                let mut path = PathBuilder::stroke(px(1.5));
                path.move_to(at(from));
                path.line_to(at(to));
                if let Ok(path) = path.build() {
                    window.paint_path(path, color);
                }
            }
        }
    }
}

/// `[left, top, width, height]` snapped outwards to whole pixels, so neighbor tiles leave no
/// seam.
fn snapped([x, y, w, h]: [f32; 4]) -> [f32; 4] {
    let (left, top) = (x.floor(), y.floor());
    [left, top, (x + w).ceil() - left, (y + h).ceil() - top]
}

/// A scroll thumb `(offset, length)` along a track of `track`, or `None` when all fits.
pub(super) fn thumb(scroll: f32, content: f32, track: f32) -> Option<(f32, f32)> {
    if content <= track + 0.5 || track <= 0.0 {
        return None;
    }
    let length = (track * track / content).max(24.0).min(track);
    let offset = scroll / (content - track) * (track - length);
    Some((offset, length))
}

/// Page placeholders and the tiles on screen, in viewport coordinates.
fn page_layers(
    state: &mut CanvasState,
    plan: &plan::Plan,
    layout: &CanvasLayout,
    cx: &mut App,
) -> Vec<AnyElement> {
    let (sx, sy) = state.scroll;
    let vh = state.viewport_size().1;
    let muted = cx.theme().muted;
    let pages = layout
        .frames()
        .iter()
        .filter(|frame| frame.top - sy < vh && frame.top + frame.height - sy > 0.0)
        .map(|frame| {
            let [left, top, width, height] =
                snapped([frame.left - sx, frame.top - sy, frame.width, frame.height]);
            div()
                .absolute()
                .left(px(left))
                .top(px(top))
                .w(px(width))
                .h(px(height))
                .bg(muted)
                .into_any_element()
        });
    let mut out: Vec<AnyElement> = pages.collect();
    let image_at = |image, [x, y, w, h]: [f32; 4]| {
        let [left, top, width, height] = snapped([x - sx, y - sy, w, h]);
        img(image)
            .absolute()
            .left(px(left))
            .top(px(top))
            .w(px(width))
            .h(px(height))
            .object_fit(ObjectFit::Fill)
            .into_any_element()
    };
    state.drew_stand_ins = !plan.visible.iter().all(|tile| state.cache.has(&tile.key));
    if state.drew_stand_ins {
        // After a zoom: the tiles of the previous zoom, stretched, until the new ones arrive.
        let (vw, vh) = state.viewport_size();
        out.extend(
            state
                .cache
                .stand_ins()
                .into_iter()
                .filter_map(|(key, image)| Some((layout.tile_content(key)?, image)))
                .filter(|([x, y, w, h], _)| {
                    x + w > sx && *x < sx + vw && y + h > sy && *y < sy + vh
                })
                .map(|(rect, image)| image_at(image, rect)),
        );
    } else {
        crate::workspace::custom_editor::images::drop_images(state.cache.drop_stand_ins(), cx);
    }
    out.extend(plan.visible.iter().filter_map(|tile| {
        let image = state.cache.draw(&tile.key)?;
        Some(image_at(image, tile.content))
    }));
    out
}

/// Everything drawn in the canvas area: pages, tiles, overlays and scroll thumbs.
fn layers(state: &mut CanvasState, plan: &plan::Plan, cx: &mut App) -> Vec<AnyElement> {
    let layout = state.layout();
    let mut out = page_layers(state, plan, &layout, cx);
    let theme = cx.theme();
    let (sx, sy) = state.scroll;
    let (vw, vh) = state.viewport_size();
    let (shapes, labels) = place_overlays(&state.overlays, &layout, state.scroll, cx);
    if !shapes.is_empty() {
        out.push(
            canvas(
                |_, _, _| {},
                move |bounds, (), window, _| paint_shapes(&shapes, bounds, window),
            )
            .absolute()
            .size_full()
            .into_any_element(),
        );
    }
    out.extend(labels.into_iter().map(|label| {
        div()
            .absolute()
            .left(px(label.at.0))
            .top(px(label.at.1))
            .px_1()
            .rounded_sm()
            .bg(theme.background.opacity(0.85))
            .text_xs()
            .text_color(label.color)
            .whitespace_nowrap()
            .child(label.text)
            .into_any_element()
    }));
    let (cw, ch) = layout.size();
    let bar = theme.muted_foreground.opacity(0.35);
    if let Some((top, height)) = thumb(sy, ch, vh) {
        out.push(
            div()
                .absolute()
                .right(px(2.0))
                .top(px(top))
                .w(px(6.0))
                .h(px(height))
                .rounded_full()
                .bg(bar)
                .into_any_element(),
        );
    }
    if let Some((left, width)) = thumb(sx, cw, vw) {
        out.push(
            div()
                .absolute()
                .bottom(px(2.0))
                .left(px(left))
                .h(px(6.0))
                .w(px(width))
                .rounded_full()
                .bg(bar)
                .into_any_element(),
        );
    }
    out
}

impl CustomEditorView {
    /// The canvas body: `base` is the focusable area that also holds the grid.
    pub(in super::super) fn render_canvas(
        &mut self,
        base: Stateful<Div>,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) -> AnyElement {
        if crate::workspace::custom_editor::images::has_retired() {
            cx.defer(crate::workspace::custom_editor::images::drop_retired);
        }
        self.sync_canvas_scale(window.scale_factor(), cx);
        let plan = self.canvas.as_mut().map_or_default(plan::plan);
        self.fetch_tiles(&plan, cx);
        let Some(state) = self.canvas.as_mut() else {
            return base.into_any_element();
        };
        state.on_screen.clear();
        state
            .on_screen
            .extend(plan.visible.iter().map(|tile| tile.key));
        let layers = layers(state, &plan, cx);
        let background = cx.theme().background;
        let measured = Rc::new(StdCell::new(state.viewport));
        let weak = cx.entity().downgrade();
        super::super::actions::with_actions(base, cx)
            .on_key_down(cx.listener(Self::on_key_down))
            .on_scroll(cx.listener(Self::on_canvas_scroll))
            .on_pinch(cx.listener(Self::on_canvas_pinch))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_canvas_mouse_down))
            .on_mouse_move(cx.listener(Self::on_canvas_mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_canvas_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_canvas_mouse_up))
            .on_action(cx.listener(|this, _: &crate::actions::ZoomIn, _, cx| {
                this.canvas_zoom_step(true, cx);
            }))
            .on_action(cx.listener(|this, _: &crate::actions::ZoomOut, _, cx| {
                this.canvas_zoom_step(false, cx);
            }))
            .on_action(cx.listener(|this, _: &crate::actions::ZoomReset, _, cx| {
                this.canvas_fit(Fit::Initial, cx);
            }))
            .bg(background)
            .children(layers)
            .on_prepaint(move |bounds: Bounds<Pixels>, _, cx| {
                let next = [
                    f32::from(bounds.origin.x),
                    f32::from(bounds.origin.y),
                    f32::from(bounds.size.width),
                    f32::from(bounds.size.height),
                ];
                if !super::super::geometry::same_viewport(measured.get(), next) {
                    measured.set(next);
                    // A notify while the window draws is dropped; update after the frame.
                    cx.defer(move |cx| {
                        let _ = weak.update(cx, |view, cx| view.set_canvas_viewport(next, cx));
                    });
                }
            })
            .into_any_element()
    }

    /// Zoom controls for the status line: −, the zoom, +, Fit Width and Fit Page.
    pub(in super::super) fn render_canvas_controls(&self, cx: &Context<'_, Self>) -> Option<Div> {
        let state: &CanvasState = self.canvas.as_ref()?;
        let percent = (state.zoom * 100.0).round();
        let fit = state.fit;
        let button = |id: &'static str, label: String, active: bool| {
            let button = Button::new(id).xsmall().label(label);
            if active {
                button.primary()
            } else {
                button.ghost()
            }
        };
        Some(
            div()
                .flex()
                .items_center()
                .gap_1()
                .child(
                    button("canvas-zoom-out", "−".into(), false)
                        .tooltip(tr!("extensions.canvas.zoom_out"))
                        .on_click(cx.listener(|this, _, _, cx| this.canvas_zoom_step(false, cx))),
                )
                .child(
                    button("canvas-zoom-actual", format!("{percent}%"), false)
                        .tooltip(tr!("extensions.canvas.actual_size"))
                        .on_click(cx.listener(|this, _, _, cx| this.canvas_actual_size(cx))),
                )
                .child(
                    button("canvas-zoom-in", "+".into(), false)
                        .tooltip(tr!("extensions.canvas.zoom_in"))
                        .on_click(cx.listener(|this, _, _, cx| this.canvas_zoom_step(true, cx))),
                )
                .child(
                    button(
                        "canvas-fit-width",
                        tr!("extensions.canvas.fit_width").into(),
                        fit == Some(Fit::Width),
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.canvas_fit(Fit::Width, cx))),
                )
                .child(
                    button(
                        "canvas-fit-page",
                        tr!("extensions.canvas.fit_page").into(),
                        fit == Some(Fit::Page),
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.canvas_fit(Fit::Page, cx))),
                ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{snapped, thumb};

    #[test]
    fn tiles_snap_outwards_and_thumbs_track_the_scroll() {
        assert_eq!(snapped([0.4, 1.6, 10.2, 2.0]), [0.0, 1.0, 11.0, 3.0]);
        assert_eq!(thumb(0.0, 100.0, 100.0), None);
        assert_eq!(thumb(0.0, 400.0, 100.0), Some((0.0, 25.0)));
        assert_eq!(thumb(300.0, 400.0, 100.0), Some((75.0, 25.0)));
        assert_eq!(
            thumb(0.0, 100_000.0, 100.0).map(|(_, length)| length),
            Some(24.0)
        );
    }
}
