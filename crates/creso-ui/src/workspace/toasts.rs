use gpui_kit::{
    Context, InteractiveElement, IntoElement, MouseButton, ParentElement,
    StatefulInteractiveElement, Styled, div,
};

use super::CresoWorkspace;

impl CresoWorkspace {
    /// Stacks app / CLI update toasts in the bottom-right corner.
    pub(super) fn render_corner_toasts(&self, cx: &Context<'_, Self>) -> Option<impl IntoElement> {
        #[cfg(target_os = "macos")]
        let app_toast = crate::updater::render_toast_card(cx);
        #[cfg(not(target_os = "macos"))]
        let app_toast = None::<gpui_kit::Div>;
        let cli_toast = self.render_cli_update_toast(cx);
        if app_toast.is_none() && cli_toast.is_none() {
            return None;
        }

        let mut stack = div()
            .id("corner-toast-stack")
            .occlude()
            .absolute()
            .right_3()
            .bottom_8()
            .flex()
            .flex_col()
            .gap_2()
            .items_end()
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .on_click(|_, _, cx| cx.stop_propagation());
        if let Some(toast) = app_toast {
            stack = stack.child(toast);
        }
        if let Some(toast) = cli_toast {
            stack = stack.child(toast);
        }
        Some(stack)
    }
}
