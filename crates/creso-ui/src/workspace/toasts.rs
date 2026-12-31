use creso_kit::{
    Context, InteractiveElement, IntoElement, MouseButton, ParentElement,
    StatefulInteractiveElement, Styled, div,
};

use super::CresoWorkspace;

impl CresoWorkspace {
    /// Stacks app / CLI / extension update and language pack toasts in the bottom-right corner.
    pub(super) fn render_corner_toasts(&self, cx: &Context<'_, Self>) -> Option<impl IntoElement> {
        let app_toast = crate::updater::render_toast_card(cx);
        let chat_cx = self.chat_render_cx(cx);
        let cli_toast = self.chat().render_cli_update_toast(&chat_cx);
        let updates_toast = super::extensions::render_extension_update_toast(self, cx);
        let language_toast = super::language_prompt::render_toast(self, cx);
        let import_toast = crate::import_chats::render_import_toast(self, cx);
        let extension_toast = self
            .extensions
            .dialogs
            .toast
            .as_ref()
            .map(|(toast, _)| toast.clone());
        if app_toast.is_none()
            && cli_toast.is_none()
            && updates_toast.is_none()
            && language_toast.is_none()
            && import_toast.is_none()
            && extension_toast.is_none()
        {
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
        if let Some(toast) = updates_toast {
            stack = stack.child(toast);
        }
        if let Some(toast) = language_toast {
            stack = stack.child(toast);
        }
        if let Some(toast) = import_toast {
            stack = stack.child(toast);
        }
        if let Some(toast) = extension_toast {
            stack = stack.child(toast);
        }
        Some(stack)
    }
}
