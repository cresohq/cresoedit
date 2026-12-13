//! The GitHub Stars badge: star icon and count of the project's GitHub repository.

use gpui_kit::component::ActiveTheme;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::{
    InteractiveElement, IntoElement, ParentElement, SharedString, StatefulInteractiveElement,
    Styled, div,
};

use super::StatusBarView;
use crate::workspace::github_stars::StarsBadge;

impl StatusBarView {
    /// `★ 1.2k`, with the repository and the exact count (or why it is missing) in a tooltip.
    pub(super) fn render_stars_badge(
        stars: &StarsBadge,
        cx: &gpui_kit::Context<'_, Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let hover_surface = theme.secondary_hover;
        let tip = SharedString::from(stars.tooltip.clone());
        div()
            .id("status-github-stars")
            .flex_shrink_0()
            .whitespace_nowrap()
            .px_1p5()
            .rounded_sm()
            .text_color(theme.foreground)
            .hover(move |s| s.bg(hover_surface))
            .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
            .child(stars.label.clone())
    }
}
