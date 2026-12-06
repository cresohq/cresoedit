//! Scroll and zoom state, and the tab's element tree.

use std::ops::Range;

use creso_extensions::paged_api::{PageSize, RenderClip};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    SharedString, Styled as _, Window, div, px,
};

use super::layout::{self, StripLayout};
use super::{
    Extension, PDF_CONTEXT, PdfCopy, PdfDelete, PdfEscape, PdfFind, PdfFirstPage, PdfHighlight,
    PdfLastPage, PdfPageDown, PdfPageUp, PdfRedo, PdfSelectAll, PdfUndo, PdfView, PdfViewEvent,
    Phase,
};

/// Scroll position, zoom, and the measured viewport.
#[derive(Debug, Clone)]
pub(super) struct ViewState {
    pub(super) zoom: f32,
    pub(super) fit_width: bool,
    /// Horizontal and vertical scroll offset in layout pixels.
    pub(super) scroll: (f32, f32),
    /// Window position and size of the page area.
    pub(super) viewport: [f32; 4],
    pub(super) scale_factor: f32,
    layout: Option<(u64, u32, StripLayout)>,
}

impl Default for ViewState {
    fn default() -> Self {
        Self {
            zoom: 1.0,
            fit_width: true,
            scroll: (0.0, 0.0),
            viewport: [0.0; 4],
            scale_factor: 2.0,
            layout: None,
        }
    }
}

impl ViewState {
    /// Pixels per point for renders.
    pub(super) fn render_scale(&self) -> f32 {
        self.zoom * self.scale_factor.max(1.0)
    }

    pub(super) const fn viewport_size(&self) -> (f32, f32) {
        (self.viewport[2], self.viewport[3])
    }

    /// The strip layout for the current edits and zoom, cached by edit revision and zoom.
    pub(super) fn layout(&mut self, revision: u64, sizes: &[PageSize]) -> &StripLayout {
        let zoom_bits = self.zoom.to_bits();
        let stale = self
            .layout
            .as_ref()
            .is_none_or(|(cached_revision, cached_zoom, _)| {
                *cached_revision != revision || *cached_zoom != zoom_bits
            });
        if stale {
            self.layout = None;
        }
        let zoom = self.zoom;
        &self
            .layout
            .get_or_insert_with(|| (revision, zoom_bits, StripLayout::new(sizes, zoom)))
            .2
    }

    pub(super) fn visible_range(&self, layout: &StripLayout) -> Range<usize> {
        layout.visible_range(self.scroll.1, self.viewport[3])
    }

    /// The part of page `index` on screen, in render pixels of that page.
    pub(super) fn visible_tile_window(&self, layout: &StripLayout, index: usize) -> [f32; 4] {
        let Some(frame) = layout.frame(index) else {
            return [0.0; 4];
        };
        let left = layout.page_left(index, self.viewport[2]);
        let scale = self.scale_factor.max(1.0);
        let x0 = (self.scroll.0 - left).max(0.0) * scale;
        let y0 = (self.scroll.1 - frame.top).max(0.0) * scale;
        let x1 = (self.scroll.0 + self.viewport[2] - left).min(frame.width) * scale;
        let y1 = (self.scroll.1 + self.viewport[3] - frame.top).min(frame.height) * scale;
        [x0, y0, x1, y1]
    }

    /// Clamps the scroll offsets to the strip.
    pub(super) fn clamp(&mut self, layout: &StripLayout) {
        self.scroll.0 = layout.clamp_scroll_x(self.scroll.0, self.viewport[2]);
        self.scroll.1 = layout.clamp_scroll(self.scroll.1, self.viewport[3]);
    }
}

/// Whether a render tile overlaps `[x0, y0, x1, y1]`.
pub(super) fn intersects(tile: RenderClip, window: [f32; 4]) -> bool {
    let [x0, y0, x1, y1] = window.map(f64::from);
    let (left, top) = (f64::from(tile.x), f64::from(tile.y));
    let (right, bottom) = (left + f64::from(tile.width), top + f64::from(tile.height));
    left < x1 && right > x0 && top < y1 && bottom > y0
}

/// A message above the pages.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Banner {
    pub(super) message: SharedString,
    pub(super) is_error: bool,
    /// Offer Save As (the original changed on disk).
    pub(super) offer_save_as: bool,
}

impl Banner {
    pub(super) fn saving() -> Self {
        Self {
            message: "Saving…".into(),
            is_error: false,
            offer_save_as: false,
        }
    }

    pub(super) fn error(message: String, offer_save_as: bool) -> Self {
        Self {
            message: message.into(),
            is_error: true,
            offer_save_as,
        }
    }
}

impl Render for PdfView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        render_span!("PdfView");
        if super::tabs::has_retired() {
            cx.defer(super::tabs::drop_retired);
        }
        let scale_factor = window.scale_factor();
        if (scale_factor - self.view.scale_factor).abs() > f32::EPSILON {
            self.view.scale_factor = scale_factor;
            self.request_visible(cx);
        }
        if self.phase == Phase::Idle && matches!(self.extension, Extension::Ready(_)) {
            self.start_open(cx);
        }
        let background = cx.theme().background;
        let body = match (&self.extension, &self.phase) {
            (_, Phase::Open | Phase::Reopening) => self.render_document(cx),
            (_, Phase::Failed(message)) => self.render_failure(message.clone(), cx),
            (Extension::Missing, _) => self.render_missing_extension(cx),
            _ => message_element("Opening the PDF…", cx),
        };
        let toolbar = self.render_toolbar(cx).into_any_element();
        let root = div()
            .id(("pdf-view", self.doc_id.raw()))
            .key_context(PDF_CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &PdfCopy, _, cx| this.copy_selection(cx)))
            .on_action(cx.listener(|this, _: &PdfSelectAll, _, cx| this.select_all(cx)))
            .on_action(cx.listener(|this, _: &PdfFind, window, cx| this.open_find(window, cx)))
            // ⌘F is also bound globally to Find in File; handle it here when it bubbles up.
            .on_action(cx.listener(|this, _: &gpui_kit::component::input::Search, window, cx| {
                this.open_find(window, cx);
            }))
            .on_action(cx.listener(|this, _: &PdfUndo, _, cx| this.undo(cx)))
            .on_action(cx.listener(|this, _: &PdfRedo, _, cx| this.redo(cx)))
            .on_action(cx.listener(|this, _: &PdfDelete, _, cx| this.delete_selected(cx)))
            .on_action(cx.listener(|this, _: &PdfHighlight, _, cx| this.highlight_selection(cx)))
            .on_action(cx.listener(|this, _: &PdfEscape, _, cx| this.escape(cx)))
            .on_action(cx.listener(|this, _: &PdfPageUp, _, cx| this.scroll_by_page(-1.0, cx)))
            .on_action(cx.listener(|this, _: &PdfPageDown, _, cx| this.scroll_by_page(1.0, cx)))
            .on_action(cx.listener(|this, _: &PdfFirstPage, _, cx| this.go_to_page(0, cx)))
            .on_action(cx.listener(|this, _: &PdfLastPage, _, cx| {
                let last = this.edits.pages().len().saturating_sub(1);
                this.go_to_page(last, cx);
            }))
            .on_action(
                cx.listener(|this, _: &crate::actions::ZoomIn, _, cx| this.zoom_step(true, cx)),
            )
            .on_action(
                cx.listener(|this, _: &crate::actions::ZoomOut, _, cx| this.zoom_step(false, cx)),
            )
            .on_action(cx.listener(|this, _: &crate::actions::ZoomReset, _, cx| this.fit_width(cx)))
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.0))
            .size_full()
            .bg(background);
        let find = self.render_find(cx);
        let banner = self.render_banner(cx);
        let panel = self.chrome.panel_open.then(|| self.render_panel(cx));
        let content = div()
            .flex()
            .flex_row()
            .flex_1()
            .min_h(px(0.0))
            .children(panel)
            .child(body);
        if self.chrome.toolbar_at_bottom {
            root.children(banner)
                .child(content)
                .children(find)
                .child(toolbar)
        } else {
            root.child(toolbar)
                .children(find)
                .children(banner)
                .child(content)
        }
    }
}

impl PdfView {
    fn render_failure(&self, message: String, cx: &Context<'_, Self>) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .flex_1()
            .gap_2()
            .items_center()
            .justify_center()
            .text_sm()
            .text_color(cx.theme().muted_foreground)
            .child(div().max_w(px(480.0)).child(message))
            .child(
                Button::new(("pdf-retry", self.doc_id.raw()))
                    .small()
                    .label("Try Again")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.phase = Phase::Idle;
                        cx.notify();
                    })),
            )
            .into_any_element()
    }

    fn render_missing_extension(&self, cx: &Context<'_, Self>) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .flex_1()
            .gap_2()
            .items_center()
            .justify_center()
            .text_sm()
            .text_color(cx.theme().muted_foreground)
            .child("Install the PDF Viewer extension to open PDF files.")
            .child(
                Button::new(("pdf-install", self.doc_id.raw()))
                    .small()
                    .primary()
                    .label("Open Extensions")
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(PdfViewEvent::OpenExtensions))),
            )
            .into_any_element()
    }

    fn render_banner(&self, cx: &Context<'_, Self>) -> Option<AnyElement> {
        let banner = self.banner.as_ref()?;
        let theme = cx.theme();
        let color = if banner.is_error {
            theme.danger
        } else {
            theme.muted_foreground
        };
        Some(
            div()
                .flex()
                .items_center()
                .gap_2()
                .px_2()
                .py_1()
                .text_xs()
                .text_color(color)
                .bg(theme.secondary)
                .border_b_1()
                .border_color(theme.border)
                .child(div().flex_1().child(banner.message.clone()))
                .children(banner.offer_save_as.then(|| {
                    Button::new(("pdf-save-as", self.doc_id.raw()))
                        .xsmall()
                        .label("Save As…")
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(PdfViewEvent::RequestSaveAs)))
                }))
                .children(banner.is_error.then(|| {
                    Button::new(("pdf-banner-close", self.doc_id.raw()))
                        .xsmall()
                        .ghost()
                        .label("Dismiss")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.banner = None;
                            cx.notify();
                        }))
                }))
                .into_any_element(),
        )
    }
}

pub(super) fn message_element(text: &'static str, cx: &Context<'_, PdfView>) -> AnyElement {
    div()
        .flex()
        .flex_1()
        .items_center()
        .justify_center()
        .text_sm()
        .text_color(cx.theme().muted_foreground)
        .child(text)
        .into_any_element()
}

/// The next preset zoom level above or below `zoom`.
pub(super) fn next_zoom(zoom: f32, zoom_in: bool) -> f32 {
    const STEPS: [f32; 16] = [
        0.1, 0.25, 0.33, 0.5, 0.67, 0.75, 0.9, 1.0, 1.25, 1.5, 2.0, 2.5, 3.0, 4.0, 6.0, 8.0,
    ];
    let next = if zoom_in {
        STEPS.iter().copied().find(|step| *step > zoom + 0.001)
    } else {
        STEPS
            .iter()
            .rev()
            .copied()
            .find(|step| *step < zoom - 0.001)
    };
    layout::clamp_zoom(next.unwrap_or(zoom))
}
