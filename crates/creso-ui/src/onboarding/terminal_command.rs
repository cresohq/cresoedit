//! macOS: the checkbox on the last wizard step that installs the `cresoedit` command when the
//! wizard is finished (see [`crate::shell_command`]). It is on by default.

use gpui_kit::component::ActiveTheme;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::{Context, Div, ParentElement, Styled, div};

use crate::modals::ActiveModal;
use crate::workspace::CresoWorkspace;

pub(super) fn render(install: bool, cx: &Context<'_, CresoWorkspace>) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_1()
        .pt_3()
        .border_t_1()
        .border_color(cx.theme().border)
        .child(
            Checkbox::new("onboarding-install-shell-command")
                .label("Install the \"cresoedit\" Terminal command")
                .checked(install)
                .on_click(cx.listener(|workspace, checked: &bool, _, cx| {
                    set_install(workspace, *checked);
                    cx.notify();
                })),
        )
        .child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(
                    "Open files and folders with \"cresoedit .\". macOS asks for your password \
                     when you finish. Change it later in Settings → Application.",
                ),
        )
}

const fn set_install(workspace: &mut CresoWorkspace, checked: bool) {
    if let Some(ActiveModal::Onboarding {
        install_command, ..
    }) = &mut workspace.modal.active
    {
        *install_command = checked;
    }
}
