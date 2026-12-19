//! Rendering of the missing-formatter modal.

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::{ActiveTheme, Disableable as _, Sizable};
use gpui_kit::{
    ClipboardItem, Context, Div, FontWeight, InteractiveElement, IntoElement, MouseButton,
    ParentElement, Render, StatefulInteractiveElement, Styled, Window, div, px,
};

use super::{FormatterInstall, InstallPhase};

const CARD_WIDTH_PX: f32 = 480.0;
const OUTPUT_MAX_HEIGHT_PX: f32 = 160.0;

impl Render for FormatterInstall {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        render_span!("FormatterInstall");
        let theme = cx.theme();
        let header = div()
            .px_4()
            .py_2p5()
            .border_b_1()
            .border_color(theme.border)
            .text_sm()
            .font_weight(FontWeight::SEMIBOLD)
            .child(format!("{} is not installed", self.tool));
        div()
            .id("formatter-install-card")
            .track_focus(&self.focus_handle)
            .flex()
            .flex_col()
            .w(px(CARD_WIDTH_PX))
            .bg(theme.popover)
            .text_color(theme.popover_foreground)
            .border_1()
            .border_color(theme.border)
            .rounded_xl()
            .shadow_xl()
            .overflow_hidden()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(header)
            .child(self.render_body(cx))
            .child(self.render_footer(cx))
    }
}

impl FormatterInstall {
    fn render_body(&self, cx: &Context<'_, Self>) -> Div {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let intro = format!(
            "{} files are formatted with {}, but it was not found on this computer.",
            self.language, self.tool
        );
        let mut body = div()
            .flex()
            .flex_col()
            .gap_2()
            .px_4()
            .py_3()
            .text_xs()
            .child(div().child(intro));
        let Some(spec) = self.spec else {
            return body.child(
                div()
                    .text_color(muted)
                    .child(format!("Install {} and format again.", self.tool)),
            );
        };
        let installer = spec.installer.display_name();
        let status = match &self.phase {
            InstallPhase::Checking => format!("Looking for {installer}…"),
            InstallPhase::Ready => format!("Install {} with {installer}:", spec.package),
            InstallPhase::Manual => format!(
                "{installer} was not found. Install {} with this command, then format again:",
                spec.package
            ),
            InstallPhase::Installing => format!(
                "Installing {} with {installer}. This can take a minute…",
                spec.package
            ),
            InstallPhase::Cancelling => format!("Stopping {installer}…"),
            InstallPhase::Failed(_) => "The install failed:".to_owned(),
            InstallPhase::Installed => format!("Installed {}.", spec.package),
        };
        body = body
            .child(div().text_color(muted).child(status))
            .child(Self::render_command(spec.command_line(), cx));
        if let InstallPhase::Failed(output) = &self.phase {
            body = body.child(
                div()
                    .id("formatter-install-output")
                    .max_h(px(OUTPUT_MAX_HEIGHT_PX))
                    .overflow_y_scroll()
                    .p_2()
                    .rounded_md()
                    .bg(theme.secondary)
                    .text_color(theme.danger)
                    .font_family(theme.mono_font_family.clone())
                    .whitespace_normal()
                    .child(output.clone()),
            );
        }
        if matches!(self.phase, InstallPhase::Manual | InstallPhase::Failed(_)) {
            let url = spec.docs_url;
            body = body.child(
                div().flex().child(
                    Button::new("formatter-install-docs")
                        .small()
                        .link()
                        .label(format!("How to install {}", spec.package))
                        .on_click(move |_, _, cx| cx.open_url(url)),
                ),
            );
        }
        body
    }

    /// The install command in a code box, with a button to copy it.
    fn render_command(command: String, cx: &Context<'_, Self>) -> Div {
        let theme = cx.theme();
        let copied = command.clone();
        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap_2()
            .pl_2()
            .pr_1()
            .py_1()
            .rounded_md()
            .bg(theme.secondary)
            .child(
                div()
                    .font_family(theme.mono_font_family.clone())
                    .child(command),
            )
            .child(
                Button::new("formatter-install-copy")
                    .xsmall()
                    .ghost()
                    .label("Copy")
                    .on_click(move |_, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()));
                    }),
            )
    }

    fn render_footer(&self, cx: &Context<'_, Self>) -> Div {
        let theme = cx.theme();
        let mut left = div().flex().items_center();
        if self.offer_dismiss {
            left = left.child(
                Checkbox::new("formatter-install-dont-show")
                    .label("Don't show again")
                    .checked(self.dont_show_again)
                    .on_click(cx.listener(|modal, checked: &bool, _, cx| {
                        modal.dont_show_again = *checked;
                        cx.notify();
                    })),
            );
        }
        let cancelling = self.phase == InstallPhase::Cancelling;
        let mut buttons = div().flex().gap_2().child(
            Button::new("formatter-install-cancel")
                .small()
                .ghost()
                .label(if cancelling {
                    "Cancelling…"
                } else {
                    "Cancel"
                })
                .disabled(cancelling)
                .on_click(cx.listener(|modal, _, _, cx| modal.cancel(cx))),
        );
        // The button shows while the installer is looked for and whenever it was found.
        if self.installer.is_some() || self.phase == InstallPhase::Checking {
            let label = match self.phase {
                InstallPhase::Installing | InstallPhase::Cancelling => "Installing…",
                InstallPhase::Failed(_) => "Try Again",
                _ => "Install",
            };
            buttons = buttons.child(
                Button::new("formatter-install-run")
                    .small()
                    .primary()
                    .label(label)
                    .loading(self.is_installing())
                    .disabled(!matches!(
                        self.phase,
                        InstallPhase::Ready | InstallPhase::Failed(_)
                    ))
                    .on_click(cx.listener(|modal, _, _, cx| modal.install(cx))),
            );
        }
        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap_2()
            .px_4()
            .py_2p5()
            .border_t_1()
            .border_color(theme.border)
            .child(left)
            .child(buttons)
    }
}
