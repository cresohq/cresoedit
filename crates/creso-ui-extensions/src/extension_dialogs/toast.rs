//! A notification with buttons, shown as a corner toast until a button or × is pressed.

use creso_extension_api::dialog::{Answer, Level, Notification, Response};
use creso_kit::component::button::{Button, ButtonVariants as _};
use creso_kit::component::{ActiveTheme, Sizable};
use creso_kit::{
    Context, EventEmitter, InteractiveElement, IntoElement, ParentElement, Render,
    StatefulInteractiveElement, Styled, Window, div, px,
};

use super::model::Origin;
use super::view::Close;
use super::{Message, Messages};

const TOAST_WIDTH_PX: f32 = 360.0;

/// Corner toast entity. Dropping it unanswered (× or a newer toast) answers it as cancelled.
#[derive(Debug)]
pub struct ExtensionToast {
    origin: Origin,
    title: String,
    notification: Notification,
    messages: Messages,
    answered: bool,
}

impl EventEmitter<Close> for ExtensionToast {}

impl Drop for ExtensionToast {
    fn drop(&mut self) {
        if !self.answered {
            self.send(Response::Cancelled);
        }
    }
}

impl ExtensionToast {
    pub const fn new(
        origin: Origin,
        title: String,
        notification: Notification,
        messages: Messages,
    ) -> Self {
        Self {
            origin,
            title,
            notification,
            messages,
            answered: false,
        }
    }

    pub const fn origin(&self) -> &Origin {
        &self.origin
    }

    /// Closes without an answer, because the session that asked stopped.
    pub const fn forget(&mut self) {
        self.answered = true;
    }

    fn answer(&mut self, response: Response, cx: &mut Context<'_, Self>) {
        if self.answered {
            return;
        }
        self.send(response);
        self.answered = true;
        cx.emit(Close);
    }

    fn send(&self, response: Response) {
        let Some(token) = self.notification.token.clone() else {
            return;
        };
        let _ = self.messages.try_send(Message::Answer {
            origin: self.origin.clone(),
            answer: Answer::new(token, response),
        });
    }
}

impl Render for ExtensionToast {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        creso_ui_shared::render_span!("ExtensionToast");
        let theme = cx.theme();
        let accent = match self.notification.level {
            Level::Warning => theme.warning,
            Level::Error => theme.danger,
            // Info, and levels of newer SDK versions, look neutral.
            _ => theme.muted_foreground,
        };
        let mut buttons = div().flex().flex_row().justify_end().gap_2();
        for (index, button) in self.notification.buttons.iter().enumerate() {
            let id = button.id.clone();
            let widget = Button::new(("extension-toast-button", index))
                .small()
                .label(button.label.clone())
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.answer(Response::button(id.clone()), cx);
                }));
            buttons = buttons.child(if index == 0 {
                widget.primary()
            } else {
                widget.ghost()
            });
        }
        div()
            .id("extension-toast")
            .w(px(TOAST_WIDTH_PX))
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .rounded_lg()
            .border_1()
            .border_color(theme.border)
            .bg(theme.popover)
            .text_color(theme.popover_foreground)
            .shadow_lg()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .text_color(accent)
                            .truncate()
                            .child(self.title.clone()),
                    )
                    .child(
                        div()
                            .id("extension-toast-close")
                            .px_1()
                            .rounded_sm()
                            .cursor_pointer()
                            .text_color(theme.muted_foreground)
                            .hover(|style| style.bg(theme.secondary_hover))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.answer(Response::Cancelled, cx);
                            }))
                            .child("×"),
                    ),
            )
            .child(div().text_sm().child(self.notification.text.clone()))
            .child(buttons)
    }
}
