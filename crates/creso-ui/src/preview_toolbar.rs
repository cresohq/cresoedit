//! The toolbar of preview tabs (images and SVGs): optional leading controls, zoom
//! controls, tab-specific actions, then the file name and a detail label. Every tab places it at
//! the same edge (Settings → image toolbar position), so a change here moves them all.

use creso_kit::component::ActiveTheme as _;
use creso_kit::component::Sizable as _;
use creso_kit::component::button::{Button, ButtonVariants as _};
use creso_kit::{
    AnyElement, App, ClickEvent, Div, ElementId, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, Stateful, Styled as _, Window, div, px, rems,
};

type Handler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

/// Zoom out, a percentage that resets the zoom, and zoom in.
pub(crate) struct ZoomControls {
    id: u64,
    zoom: f32,
    reset_tooltip: SharedString,
    on_out: Handler,
    on_reset: Handler,
    on_in: Handler,
}

impl ZoomControls {
    pub(crate) fn new(
        id: u64,
        zoom: f32,
        reset_tooltip: impl Into<SharedString>,
        on_out: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
        on_reset: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
        on_in: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id,
            zoom,
            reset_tooltip: reset_tooltip.into(),
            on_out: Box::new(on_out),
            on_reset: Box::new(on_reset),
            on_in: Box::new(on_in),
        }
    }
}

/// Builder for one preview toolbar.
pub(crate) struct PreviewToolbar {
    id: ElementId,
    at_bottom: bool,
    leading: Vec<AnyElement>,
    zoom: Option<ZoomControls>,
    actions: Vec<AnyElement>,
    name: SharedString,
    detail: SharedString,
}

impl PreviewToolbar {
    pub(crate) fn new(
        id: impl Into<ElementId>,
        at_bottom: bool,
        name: impl Into<SharedString>,
        detail: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            at_bottom,
            leading: Vec::new(),
            zoom: None,
            actions: Vec::new(),
            name: name.into(),
            detail: detail.into(),
        }
    }

    /// Controls before the zoom buttons (for example SVG Preview/Code).
    pub(crate) fn leading(mut self, elements: impl IntoIterator<Item = AnyElement>) -> Self {
        self.leading.extend(elements);
        self
    }

    pub(crate) fn zoom(mut self, zoom: Option<ZoomControls>) -> Self {
        self.zoom = zoom;
        self
    }

    /// Tab-specific actions after the zoom controls.
    pub(crate) fn actions(mut self, elements: impl IntoIterator<Item = AnyElement>) -> Self {
        self.actions.extend(elements);
        self
    }

    pub(crate) fn render(self, cx: &App) -> Stateful<Div> {
        let theme = cx.theme();
        let mut row = div()
            .id(self.id)
            .flex()
            .items_center()
            .gap_1()
            .px_2()
            .py_1()
            .flex_shrink_0()
            .border_color(theme.border)
            .bg(theme.secondary)
            .text_xs()
            .text_color(theme.muted_foreground);
        row = if self.at_bottom {
            row.border_t_1()
        } else {
            row.border_b_1()
        };
        row.children(self.leading)
            .children(self.zoom.map(|zoom| zoom_controls(zoom, cx)))
            .children(self.actions)
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .overflow_hidden()
                    .text_ellipsis()
                    .child(self.name),
            )
            .child(div().flex_shrink_0().child(self.detail))
    }
}

/// A thin vertical divider between toolbar groups.
pub(crate) fn separator(cx: &App) -> AnyElement {
    div()
        .w(px(1.0))
        .h(rems(1.0))
        .mx_1()
        .bg(cx.theme().border)
        .into_any_element()
}

fn zoom_controls(zoom: ZoomControls, cx: &App) -> AnyElement {
    let percent = f64::from(zoom.zoom).mul_add(100.0, 0.0).round();
    div()
        .flex()
        .items_center()
        .gap_1()
        .child(
            Button::new(("preview-zoom-out", zoom.id))
                .xsmall()
                .ghost()
                .label("−")
                .tooltip(tr!("app.preview_toolbar.zoom_out"))
                .on_click(zoom.on_out),
        )
        .child(
            Button::new(("preview-zoom-reset", zoom.id))
                .xsmall()
                .ghost()
                .label(format!("{percent}%"))
                .tooltip(zoom.reset_tooltip)
                .on_click(zoom.on_reset),
        )
        .child(
            Button::new(("preview-zoom-in", zoom.id))
                .xsmall()
                .ghost()
                .label("+")
                .tooltip(tr!("app.preview_toolbar.zoom_in"))
                .on_click(zoom.on_in),
        )
        .child(separator(cx))
        .into_any_element()
}
