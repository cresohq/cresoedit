//! The card that replaces the pull requests or Actions view until `gh` can be used.

use creso_github::GhStatus;
use creso_kit::assets::IconName as LucideIcon;
use creso_kit::component::Sizable;
use creso_kit::component::button::{Button, ButtonVariants};
use creso_kit::{Context, Div, ParentElement, Styled, Window, div};
use creso_ui_shared::view_helpers::{card, hint_row};

/// A view that needs a signed-in GitHub CLI.
pub(crate) trait NeedsGh: Sized + 'static {
    /// Element IDs of the install, sign-in, and check buttons.
    const BUTTON_IDS: [&'static str; 3];

    /// Says what the view needs `gh` for.
    fn missing_text() -> &'static str;
    fn install_gh(&self, window: &mut Window, cx: &mut Context<'_, Self>);
    fn sign_into_gh(&self, window: &mut Window, cx: &mut Context<'_, Self>);
    fn check_again(&mut self, cx: &mut Context<'_, Self>);
}

/// Offers to install `gh` or to sign in.
pub(crate) fn render_gh_setup<V: NeedsGh>(status: &GhStatus, cx: &Context<'_, V>) -> Div {
    let [install, login, recheck] = V::BUTTON_IDS;
    let (text, button) = match status {
        GhStatus::Missing => (
            V::missing_text(),
            Button::new(install)
                .label(tr!("git.shared.install_gh"))
                .on_click(cx.listener(|view, _, window, cx| view.install_gh(window, cx))),
        ),
        GhStatus::SignedOut { .. } | GhStatus::Ready { .. } => (
            tr!("git.shared.the_github_cli_is_installed_but"),
            Button::new(login)
                .label(tr!("git.shared.sign_in_with_gh_auth_login"))
                .on_click(cx.listener(|view, _, window, cx| view.sign_into_gh(window, cx))),
        ),
    };
    let recheck = Button::new(recheck)
        .small()
        .ghost()
        .label(tr!("git.shared.check_again"))
        .on_click(cx.listener(|view, _, _, cx| view.check_again(cx)));
    card(cx)
        .gap_2()
        .p_3()
        .child(hint_row(LucideIcon::Info, text, cx))
        .child(
            div()
                .flex()
                .flex_row()
                .gap_2()
                .child(button.small().primary())
                .child(recheck),
        )
}
