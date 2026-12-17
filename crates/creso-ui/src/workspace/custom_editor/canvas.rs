//! Canvas editor tabs (`surface = "canvas"`): the extension draws tiles, the host scrolls,
//! zooms, caches and composes them, and draws overlay shapes above them.
//!
//! Free when unused: only a tab whose layout has a canvas holds a [`CanvasState`]. Tiles are
//! requested while the tab draws (a hidden tab asks for nothing), decoded on the background
//! executor, and dropped from the GPU atlas when the cache evicts them.

mod cache;
mod input;
pub(crate) mod layout;
mod plan;
mod render;

use std::sync::Arc;

use creso_extensions::ExtensionError;
use creso_extensions::editors::{
    CanvasUpdate, Changed, OpenDocument, Overlay, PageSize, TilePixels, TileRequest,
};
use gpui_kit::{Context, RenderImage};

use self::cache::{Ticket, TileCache};
use self::layout::{CanvasLayout, TileKey};
use super::view::CustomEditorView;

/// Draws tiles: the extension's document, or a fake one in the render-count harness.
pub(crate) trait TileSource: Send + Sync {
    /// Draws one tile. Blocking; runs on the background executor.
    ///
    /// # Errors
    /// Fails when the tile cannot be drawn.
    fn tile(&self, request: TileRequest) -> Result<TilePixels, ExtensionError>;
}

impl TileSource for OpenDocument {
    fn tile(&self, request: TileRequest) -> Result<TilePixels, ExtensionError> {
        Self::tile(self, request)
    }
}

/// How the zoom follows the viewport.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Fit {
    /// Fit the page, but never above 100 % (single page); fit the width (pages).
    Initial,
    Width,
    Page,
}

/// The canvas of one tab.
pub(crate) struct CanvasState {
    pub(super) pages: Vec<PageSize>,
    pub(super) zoom: f32,
    pub(super) fit: Option<Fit>,
    /// Scroll offset in screen pixels.
    pub(super) scroll: (f32, f32),
    /// The last scroll went down (or right); the lookahead follows it.
    pub(super) ahead_down: bool,
    pub(super) scale_factor: f32,
    pub(super) cache: TileCache<Arc<RenderImage>>,
    pub(super) source: Option<Arc<dyn TileSource>>,
    /// Page used for the last request, even if the user scrolled during it.
    pub(super) input_page: Option<u32>,
    /// Some only while the current overlays request page changes.
    pub(super) overlay_page: Option<u32>,
    thumb_grab: Option<f32>,
    pub(super) overlays: Arc<[Overlay]>,
    /// The page a press started on, while the button is held.
    pub(super) pressed: Option<u32>,
    /// Tiles drawn in the last frame; only their arrival needs a new frame.
    pub(super) on_screen: Vec<TileKey>,
    /// The last frame painted tiles of the previous zoom.
    pub(super) drew_stand_ins: bool,
    /// The layout for the current pages, zoom and viewport, built once.
    layout: std::cell::RefCell<Option<std::rc::Rc<CanvasLayout>>>,
    /// The canvas area `[x, y, width, height]` in the window from the last frame.
    pub(super) viewport: [f32; 4],
    /// Tiles requested from the source so far (render-count harness).
    #[cfg(test)]
    pub(super) tile_requests: usize,
}

impl CanvasState {
    fn new(pages: Vec<PageSize>) -> Self {
        Self {
            pages,
            zoom: 1.0,
            fit: Some(Fit::Initial),
            scroll: (0.0, 0.0),
            ahead_down: true,
            scale_factor: 1.0,
            cache: TileCache::default(),
            source: None,
            overlays: Arc::from(Vec::new()),
            input_page: None,
            overlay_page: None,
            thumb_grab: None,
            pressed: None,
            on_screen: Vec::new(),
            drew_stand_ins: false,
            layout: std::cell::RefCell::new(None),
            viewport: [0.0; 4],
            #[cfg(test)]
            tile_requests: 0,
        }
    }

    pub(super) const fn viewport_size(&self) -> (f32, f32) {
        (self.viewport[2], self.viewport[3])
    }

    /// The pages placed at the current zoom in the current viewport (rebuilt only when one of
    /// them changed).
    pub(super) fn layout(&self) -> std::rc::Rc<CanvasLayout> {
        let mut cached = self.layout.borrow_mut();
        if let Some(layout) = cached.as_ref()
            && layout.matches(&self.pages, self.zoom, self.viewport_size())
        {
            return std::rc::Rc::clone(layout);
        }
        let layout = std::rc::Rc::new(CanvasLayout::new(
            &self.pages,
            self.zoom,
            self.viewport_size(),
        ));
        *cached = Some(std::rc::Rc::clone(&layout));
        layout
    }

    /// Applies the fit mode to the current viewport. Returns whether the zoom changed.
    pub(super) fn refit(&mut self) -> bool {
        let viewport = self.viewport_size();
        if viewport.0 <= 0.0 || viewport.1 <= 0.0 {
            return false;
        }
        let zoom = match self.fit {
            None => return false,
            Some(Fit::Width) => layout::fit_width_zoom(&self.pages, viewport.0),
            Some(Fit::Page) => layout::fit_page_zoom(&self.pages, viewport),
            Some(Fit::Initial) if self.pages.len() > 1 => {
                layout::fit_width_zoom(&self.pages, viewport.0)
            }
            Some(Fit::Initial) => layout::fit_page_zoom(&self.pages, viewport).min(1.0),
        };
        let changed = (zoom - self.zoom).abs() > f32::EPSILON;
        self.zoom = zoom;
        self.clamp_scroll();
        changed
    }

    pub(super) fn clamp_scroll(&mut self) {
        let (max_x, max_y) = self.layout().max_scroll(self.viewport_size());
        self.scroll = (
            self.scroll.0.clamp(0.0, max_x),
            self.scroll.1.clamp(0.0, max_y),
        );
    }

    /// Takes new page sizes (pages deleted, rotated, reordered): refits the zoom and keeps the
    /// scroll inside the new content, so a view below the last page never stays blank. Returns
    /// the dropped tiles.
    pub(super) fn replace_pages(&mut self, pages: Vec<PageSize>) -> Vec<Arc<RenderImage>> {
        self.pages = pages;
        // A press on a page that is gone ends here.
        self.pressed = None;
        let dropped = self.cache.clear();
        self.refit();
        self.clamp_scroll();
        dropped
    }

    /// The scale tiles are drawn at now.
    pub(super) fn scale_milli(&self) -> u32 {
        layout::scale_milli(self.zoom, self.scale_factor)
    }
}

impl CustomEditorView {
    /// Follows the layout's canvas: creates the state, or drops the tiles when the size changed.
    pub(super) fn sync_canvas_layout(&mut self, cx: &mut Context<'_, Self>) {
        let Some(canvas) = self.layout.canvas.as_ref() else {
            if let Some(mut state) = self.canvas.take() {
                crate::workspace::custom_editor::images::drop_images(state.cache.clear(), cx);
            }
            return;
        };
        // A canvas has no host cursor: every key goes to the extension.
        self.layout.own_navigation = true;
        self.layout.selection_events = false;
        let pages = canvas.page_sizes();
        let source = self
            .document
            .clone()
            .map(|document| document as Arc<dyn TileSource>);
        match self.canvas.as_mut() {
            Some(state) if state.pages == pages => {}
            Some(state) => {
                let dropped = state.replace_pages(pages);
                crate::workspace::custom_editor::images::drop_images(dropped, cx);
            }
            None => self.canvas = Some(CanvasState::new(pages)),
        }
        if let (Some(state), Some(source)) = (self.canvas.as_mut(), source) {
            state.source = Some(source);
        }
    }

    /// Applies what an effect changed on the canvas.
    pub(super) fn apply_canvas_effect(
        &mut self,
        changed: Changed,
        update: Option<CanvasUpdate>,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(state) = self.canvas.as_mut() else {
            return;
        };
        if changed == Changed::All {
            state.cache.mark_all_stale();
        }
        let Some(update) = update else {
            return;
        };
        if !update.redraw.is_empty() && changed != Changed::All {
            let layout = state.layout();
            let scale = state.scale_milli();
            let keys: Vec<TileKey> = update
                .redraw
                .iter()
                .flat_map(|region| {
                    layout.tiles_in_region(
                        region.page,
                        [region.x, region.y, region.width, region.height],
                        scale,
                    )
                })
                .collect();
            state.cache.mark_stale(&keys);
        }
        if let Some(overlays) = update.overlays {
            state.overlay_page = if update.view_events {
                state.input_page.or_else(|| state.view_page())
            } else {
                None
            };
            state.overlays = overlays.into();
        }
        if let Some(region) = update.reveal {
            state.reveal(region);
        }
        cx.notify();
    }

    /// Requests the missing and stale tiles of `plan`: the visible area, then the screen ahead.
    pub(super) fn fetch_tiles(&mut self, plan: &plan::Plan, cx: &Context<'_, Self>) {
        let Some(state) = self.canvas.as_mut() else {
            return;
        };
        let Some(source) = state.source.clone() else {
            return;
        };
        let tickets = state.cache.take_requests(&plan.wanted);
        #[cfg(test)]
        {
            state.tile_requests += tickets.len();
        }
        for ticket in tickets {
            let Some(tile) = plan.tile(ticket.key) else {
                continue;
            };
            let request = TileRequest {
                page: ticket.key.page,
                scale: layout::to_f32(ticket.key.scale_milli) / 1000.0,
                x: tile.pixels[0],
                y: tile.pixels[1],
                width: tile.pixels[2],
                height: tile.pixels[3],
            };
            spawn_tile(Arc::clone(&source), ticket, request, cx);
        }
    }
}

/// Draws and decodes one tile on the background executor and stores it when it arrives.
fn spawn_tile(
    source: Arc<dyn TileSource>,
    ticket: Ticket,
    request: TileRequest,
    cx: &Context<'_, CustomEditorView>,
) {
    cx.spawn(async move |this, cx| {
        let image = cx
            .background_executor()
            .spawn(async move {
                let pixels = source.tile(request)?;
                let bytes = pixels.bgra.len();
                image::RgbaImage::from_raw(pixels.width, pixels.height, pixels.bgra)
                    .map(|buffer| {
                        let frame = image::Frame::new(buffer);
                        (Arc::new(RenderImage::new(vec![frame])), bytes)
                    })
                    .ok_or(ExtensionError::InvalidResponse)
            })
            .await;
        let _ = this.update(cx, |view, cx| {
            let Some(state) = view.canvas.as_mut() else {
                return;
            };
            let shown = match image {
                Ok((image, bytes)) => {
                    let (taken, dropped) = state.cache.insert(ticket, image, bytes);
                    // An evicted stand-in may still be painted by the last frame.
                    let evicted_shown = state.drew_stand_ins && !dropped.is_empty();
                    crate::workspace::custom_editor::images::drop_images(dropped, cx);
                    (taken && state.on_screen.contains(&ticket.key)) || evicted_shown
                }
                Err(error) => {
                    state.cache.failed(ticket);
                    tracing::debug!(%error, ?ticket, "canvas tile failed");
                    false
                }
            };
            if shown {
                cx.notify();
            } else {
                // A tile of the screen ahead, an outdated answer or a failure: no frame, but the
                // slot goes to the next tile still missing.
                let plan = plan::plan(state);
                view.fetch_tiles(&plan, cx);
            }
        });
    })
    .detach();
}

impl CustomEditorView {
    /// Records the canvas area's window position and size from the last layout.
    pub(super) fn set_canvas_viewport(&mut self, viewport: [f32; 4], cx: &mut Context<'_, Self>) {
        let Some(state) = self.canvas.as_mut() else {
            return;
        };
        if super::geometry::same_viewport(state.viewport, viewport) {
            return;
        }
        state.viewport = viewport;
        state.refit();
        state.clamp_scroll();
        self.notify_if(true, cx);
    }

    /// Follows the zoom and the window's scale factor: tiles of another scale are dropped.
    pub(super) fn sync_canvas_scale(&mut self, scale_factor: f32, cx: &mut Context<'_, Self>) {
        let Some(state) = self.canvas.as_mut() else {
            return;
        };
        state.scale_factor = scale_factor;
        let dropped = state.cache.set_scale(state.scale_milli());
        crate::workspace::custom_editor::images::drop_images(dropped, cx);
    }
}

/// Tiles of one flat color, drawn at once, for the render-count harness.
#[cfg(test)]
pub(crate) struct FakeTiles;

#[cfg(test)]
impl TileSource for FakeTiles {
    fn tile(&self, request: TileRequest) -> Result<TilePixels, ExtensionError> {
        let length = usize::try_from(request.width * request.height * 4).unwrap_or(0);
        Ok(TilePixels {
            width: request.width,
            height: request.height,
            bgra: [200, 180, 160, 255]
                .into_iter()
                .cycle()
                .take(length)
                .collect(),
        })
    }
}

impl CustomEditorView {
    /// Shows `pages` from `source` without an extension (render-count harness).
    #[cfg(test)]
    pub(crate) fn open_fake_canvas_for_perf(
        &mut self,
        pages: Vec<PageSize>,
        source: Arc<dyn TileSource>,
        cx: &mut Context<'_, Self>,
    ) {
        self.phase = super::view::Phase::Open;
        self.layout = creso_extensions::editors::Layout {
            canvas: Some(creso_extensions::editors::Canvas {
                pages,
                ..Default::default()
            }),
            ..Default::default()
        };
        self.sync_canvas_layout(cx);
        if let Some(state) = self.canvas.as_mut() {
            state.source = Some(source);
        }
        cx.notify();
    }
}

impl CustomEditorView {
    /// Tiles drawn in the last frame and how many of them had pixels (render-count harness).
    #[cfg(test)]
    pub(crate) fn canvas_tiles_for_perf(&self) -> (usize, usize) {
        self.canvas.as_ref().map_or((0, 0), |state| {
            let drawn = state.on_screen.iter().filter(|key| state.cache.has(key));
            (state.on_screen.len(), drawn.count())
        })
    }

    /// Tiles requested from the source since the tab opened (render-count harness).
    #[cfg(test)]
    pub(crate) fn canvas_tile_requests_for_perf(&self) -> usize {
        self.canvas.as_ref().map_or(0, |state| state.tile_requests)
    }

    /// Applies `effect` as if the extension had answered an input (render-count harness).
    #[cfg(test)]
    pub(crate) fn apply_effect_for_perf(
        &mut self,
        effect: creso_extensions::editors::Effect,
        cx: &mut Context<'_, Self>,
    ) {
        self.apply_effect(effect, cx);
    }
}

impl Drop for CanvasState {
    fn drop(&mut self) {
        // Closing the tab: no app context here, so the next render frees them.
        crate::workspace::custom_editor::images::retire_images(self.cache.clear());
    }
}

#[cfg(test)]
mod tests;
