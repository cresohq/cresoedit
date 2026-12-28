// Modified for creso-kit; see kit/ORIGIN.md.
use crate::{ActiveTheme, StyledExt};
use gpui::{
    App, Axis, Div, Hsla, IntoElement, ParentElement, RenderOnce, StyleRefinement, Styled, Window,
    div, prelude::FluentBuilder as _, px,
};

/// A separator that can be either vertical or horizontal.
///
/// Use it to group related content: a horizontal rule between sections of a
/// form or menu, and a vertical rule between the items of a toolbar or status
/// bar. The line is one pixel wide and uses the theme's border color unless
/// [`color`](Self::color) sets another one.
///
/// Start with [`horizontal`](Self::horizontal) or
/// [`vertical`](Self::vertical). A vertical separator
/// fills the height of its container, so give the row it
/// sits in a height. The element implements [`Styled`] as well, so it can be
/// sized, colored, and spaced like any other element.
///
/// # Examples
///
/// ```rust
/// use gpui::{div, ParentElement as _, Styled as _};
/// use creso_kit_component::separator::Separator;
///
/// // Between actions in a toolbar.
/// let _toolbar = div()
///     .flex()
///     .items_center()
///     .child("Copy")
///     .child(Separator::vertical())
///     .child("Paste");
/// ```
#[derive(IntoElement)]
pub struct Separator {
    base: Div,
    style: StyleRefinement,
    axis: Axis,
    color: Option<Hsla>,
}

impl Separator {
    /// Creates a vertical separator.
    pub fn vertical() -> Self {
        Self {
            base: div().h_full(),
            axis: Axis::Vertical,
            color: None,
            style: StyleRefinement::default(),
        }
    }

    fn render_base(axis: Axis) -> Div {
        div().absolute().map(|this| match axis {
            Axis::Vertical => this.w(px(1.)).h_full(),
            Axis::Horizontal => this.h(px(1.)).w_full(),
        })
    }

    fn render_solid(axis: Axis, color: Hsla) -> impl IntoElement {
        Self::render_base(axis).bg(color)
    }
}

impl Styled for Separator {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for Separator {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let color = self.color.unwrap_or(cx.theme().border);
        let axis = self.axis;

        self.base
            .flex()
            .flex_shrink_0()
            .items_center()
            .justify_center()
            .refine_style(&self.style)
            .child(Self::render_solid(axis, color))
    }
}
