//! The page area: visible pages with their bitmaps (or a scaled older one while zooming),
//! highlights, search hits, and the text selection drawn on top.

use std::cell::Cell;
use std::rc::Rc;

use creso_extensions::paged_api::{PageRotation, PageSize};
use gpui_kit::base::ElementExt as _;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{
    AnyElement, Bounds, Context, Hsla, InteractiveElement as _, IntoElement, MouseButton,
    ObjectFit, ParentElement as _, Pixels, Styled as _, StyledImage as _, div, img, px, rgb,
};

use super::cache::BitmapKey;
use super::layout::{PageFrame, page_rect_to_frame};
use super::selection::line_boxes;
use super::{PdfView, layout};

/// One page placed on screen.
#[derive(Debug, Clone, Copy)]
pub(super) struct PlacedPage {
    pub(super) index: usize,
    pub(super) source: u32,
    pub(super) rotation: PageRotation,
    /// Source size before the user's rotation.
    pub(super) size: PageSize,
    pub(super) frame: PageFrame,
    pub(super) left: f32,
}

impl PdfView {
    /// Visible pages with their positions in strip coordinates.
    pub(super) fn placed_pages(&mut self) -> Vec<PlacedPage> {
        let sizes = self.display_sizes();
        let viewport_width = self.view.viewport_size().0;
        let (scroll_top, viewport_height) = (self.view.scroll.1, self.view.viewport[3]);
        let layout = self.view.layout(self.edit_revision, &sizes);
        let range = layout.visible_range(scroll_top, viewport_height);
        range
            .filter_map(|index| {
                let frame = layout.frame(index)?;
                let left = layout.page_left(index, viewport_width);
                let entry = self.edits.pages().get(index).copied()?;
                Some(PlacedPage {
                    index,
                    source: entry.source,
                    rotation: entry.rotation,
                    size: self.pages.get(entry.source as usize).copied()?,
                    frame,
                    left,
                })
            })
            .collect()
    }

    pub(super) fn render_document(&mut self, cx: &Context<'_, Self>) -> AnyElement {
        let placed = self.placed_pages();
        let sizes = self.display_sizes();
        let strip_height = self.view.layout(self.edit_revision, &sizes).height();
        let theme = cx.theme();
        let (scroll_x, scroll_y) = self.view.scroll;
        let measured = Rc::new(Cell::new(self.view.viewport));
        let weak = cx.entity().downgrade();
        let pages: Vec<AnyElement> = placed
            .iter()
            .map(|page| {
                self.render_page(page, cx)
                    .left(px(page.left - scroll_x))
                    .top(px(page.frame.top - scroll_y))
                    .into_any_element()
            })
            .collect();
        let (_, viewport_height) = self.view.viewport_size();
        let scrollbar = (strip_height > viewport_height && viewport_height > 0.0).then(|| {
            let thumb = (viewport_height / strip_height * viewport_height).max(24.0);
            let top =
                scroll_y / (strip_height - viewport_height).max(1.0) * (viewport_height - thumb);
            div()
                .absolute()
                .right(px(2.0))
                .top(px(top))
                .w(px(6.0))
                .h(px(thumb))
                .rounded_full()
                .bg(theme.muted_foreground.opacity(0.35))
        });
        div()
            .id(("pdf-pages", self.doc_id.raw()))
            .relative()
            .flex_1()
            .min_w(px(0.0))
            .h_full()
            .overflow_hidden()
            .bg(theme.muted)
            .on_scroll(cx.listener(Self::on_scroll))
            .on_pinch(cx.listener(Self::on_pinch))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .children(pages)
            .children(scrollbar)
            .on_prepaint(move |bounds: Bounds<Pixels>, _, cx| {
                let next = [
                    f32::from(bounds.origin.x),
                    f32::from(bounds.origin.y),
                    f32::from(bounds.size.width),
                    f32::from(bounds.size.height),
                ];
                if !same_viewport(measured.get(), next) {
                    measured.set(next);
                    let _ = weak.update(cx, |view, cx| view.set_viewport(next, cx));
                }
            })
            .into_any_element()
    }

    fn render_page(&self, page: &PlacedPage, cx: &Context<'_, Self>) -> gpui_kit::Div {
        let theme = cx.theme();
        let zoom = self.view.zoom;
        let scale_milli = self.scale_milli();
        let key = BitmapKey {
            session: self.session,
            source: page.source,
            rotation: page.rotation,
            scale_milli,
            tile: None,
        };
        let mut element = div()
            .absolute()
            .w(px(page.frame.width))
            .h(px(page.frame.height))
            .bg(rgb(0x00FF_FFFF))
            .border_1()
            .border_color(theme.border)
            .overflow_hidden();
        if self.selected_pages.contains(&page.index) {
            element = element.border_2().border_color(theme.primary);
        }
        if let Some(image) = self.cache.get(&key) {
            element = element.child(full_image(image));
        } else {
            // Older scale first, sharp tiles on top as they arrive.
            if let Some(image) =
                self.cache
                    .closest(self.session, page.source, page.rotation, scale_milli)
            {
                element = element.child(full_image(image));
            }
            element = element.children(self.render_tiles(page, scale_milli));
        }
        let rect_element = |rect: [f32; 4], color: Hsla| {
            let [x0, y0, x1, y1] = page_rect_to_frame(page.size, page.rotation, zoom, rect);
            div()
                .absolute()
                .left(px(x0))
                .top(px(y0))
                .w(px(x1 - x0))
                .h(px(y1 - y0))
                .bg(color)
        };
        for highlight in self.edits.highlights_on(page.source) {
            let [red, green, blue] = highlight.color.rgb();
            let mut color: Hsla = rgb(u32::from_be_bytes([0, red, green, blue])).into();
            color.a = 0.4;
            let selected = self.selected_highlight == Some(highlight.id);
            for quad in &highlight.quads {
                let mut quad_element = rect_element(*quad, color);
                if selected {
                    quad_element = quad_element.border_1().border_color(theme.primary);
                }
                element = element.child(quad_element);
            }
        }
        if let Some(chars) = self.text.pages.get(&page.source) {
            for (current, hit) in self.search.hits_on(page.source) {
                let range = hit.start as usize..(hit.start + hit.len) as usize;
                let color = if current {
                    theme.warning.opacity(0.6)
                } else {
                    theme.warning.opacity(0.3)
                };
                for rect in line_boxes(chars, range) {
                    element = element.child(rect_element(rect, color));
                }
            }
            if let Some(selection) = self.selection {
                let ranges =
                    selection.page_ranges(|index| (index == page.index).then_some(chars.len()));
                for (_, range) in ranges {
                    for rect in line_boxes(chars, range) {
                        element = element.child(rect_element(rect, theme.selection.opacity(0.5)));
                    }
                }
            }
        }
        element
    }

    fn render_tiles(&self, page: &PlacedPage, scale_milli: u32) -> Vec<AnyElement> {
        let scale = self.view.scale_factor.max(1.0);
        let (width, height) = creso_extensions::paged_api::render_output_size(
            page.size,
            page.rotation,
            self.view.render_scale(),
        );
        if width <= layout::TILE_SIDE && height <= layout::TILE_SIDE {
            return Vec::new();
        }
        layout::plan_tiles(width, height)
            .into_iter()
            .filter_map(|tile| {
                let key = BitmapKey {
                    session: self.session,
                    source: page.source,
                    rotation: page.rotation,
                    scale_milli,
                    tile: Some((tile.x, tile.y, tile.width, tile.height)),
                };
                let image = self.cache.get(&key)?;
                let to_layout = |pixels: u32| px(pixels_to_layout(pixels, scale));
                Some(
                    img(image)
                        .absolute()
                        .left(to_layout(tile.x))
                        .top(to_layout(tile.y))
                        .w(to_layout(tile.width))
                        .h(to_layout(tile.height))
                        .object_fit(ObjectFit::Fill)
                        .into_any_element(),
                )
            })
            .collect()
    }

    /// Records the page area's window position and size from the last layout.
    pub(super) fn set_viewport(&mut self, viewport: [f32; 4], cx: &mut Context<'_, Self>) {
        if same_viewport(self.view.viewport, viewport) {
            return;
        }
        self.view.viewport = viewport;
        if self.view.fit_width {
            let sizes = self.display_sizes();
            self.view.zoom = layout::fit_width_zoom(&sizes, viewport[2]);
        }
        self.clamp_scroll();
        self.request_visible(cx);
        cx.notify();
    }

    pub(super) fn clamp_scroll(&mut self) {
        let sizes = self.display_sizes();
        let layout = self.view.layout(self.edit_revision, &sizes).clone();
        self.view.clamp(&layout);
    }

    /// Window position to (display page index, page point), if it is on a page.
    pub(super) fn page_point_at(
        &mut self,
        position: gpui_kit::Point<Pixels>,
    ) -> Option<(usize, (f32, f32))> {
        let x = f32::from(position.x) - self.view.viewport[0] + self.view.scroll.0;
        let y = f32::from(position.y) - self.view.viewport[1] + self.view.scroll.1;
        let placed = self.placed_pages();
        let nearest = placed.iter().min_by(|a, b| {
            distance(a.frame, y)
                .partial_cmp(&distance(b.frame, y))
                .unwrap_or(std::cmp::Ordering::Equal)
        })?;
        let local = (
            (x - nearest.left).clamp(0.0, nearest.frame.width),
            (y - nearest.frame.top).clamp(0.0, nearest.frame.height),
        );
        Some((
            nearest.index,
            layout::frame_to_page(nearest.size, nearest.rotation, self.view.zoom, local),
        ))
    }
}

/// Whether two measured viewports match within a hundredth of a pixel.
fn same_viewport(a: [f32; 4], b: [f32; 4]) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.01)
}

/// Render pixels to layout pixels.
#[expect(
    clippy::cast_precision_loss,
    reason = "tile offsets stay far below 2^24 pixels, where f32 is exact"
)]
fn pixels_to_layout(pixels: u32, scale: f32) -> f32 {
    pixels as f32 / scale
}

fn distance(frame: PageFrame, y: f32) -> f32 {
    if y < frame.top {
        frame.top - y
    } else if y > frame.bottom() {
        y - frame.bottom()
    } else {
        0.0
    }
}

fn full_image(image: std::sync::Arc<gpui_kit::RenderImage>) -> AnyElement {
    img(image)
        .absolute()
        .left_0()
        .top_0()
        .size_full()
        .object_fit(ObjectFit::Fill)
        .into_any_element()
}
