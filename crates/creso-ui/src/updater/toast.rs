//! The update toast in the corner of the window: what it says and offers in each phase.

use gpui_kit::component::{ActiveTheme, Sizable, spinner::Spinner};
use gpui_kit::{
    App, Div, FontWeight, Hsla, InteractiveElement, IntoElement, MouseButton, ParentElement,
    StatefulInteractiveElement, Styled, div, px, rems,
};

use super::linux::Offer;
use super::{UpdatePhase, UpdateState, run_action};
use crate::workspace::toast_card::TOAST_WIDTH_REMS;

/// Something the user can do from the toast or the settings row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UpdateAction {
    /// Hide the toast.
    Dismiss,
    /// Download and install the update.
    Install,
    /// Restart into the installed update.
    Restart,
    /// Open the downloaded `.deb` with the system's installer.
    OpenInstaller,
    /// Copy the command that installs the downloaded package.
    CopyInstallCommand,
    /// Open the release page in the browser.
    OpenReleasePage,
}

/// The content of the toast.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ToastModel {
    pub(super) title: &'static str,
    pub(super) detail: String,
    /// Work in progress: a spinner, no buttons, cannot be dismissed.
    pub(super) busy: bool,
    /// Buttons from left to right. The last one is the main action.
    pub(super) actions: Vec<(&'static str, UpdateAction)>,
}

/// What the toast text depends on besides the phase.
#[derive(Debug, Clone, Copy)]
pub(super) struct ToastFacts<'a> {
    pub(super) offer: Offer,
    /// Version of the available update.
    pub(super) version: Option<&'a str>,
    /// Version that is running.
    pub(super) current: &'a str,
    /// Command that installs the downloaded package.
    pub(super) command: Option<&'a str>,
}

/// Whether the toast shows. macOS shows it for an available update (until dismissed) and while
/// installing. Linux also shows the result of a manual check and of an installation.
pub(super) const fn toast_is_visible(phase: &UpdatePhase, dismissed: bool, mac: bool) -> bool {
    match phase {
        // Keep progress feedback until the install finished (or Sparkle relaunched the app).
        UpdatePhase::Installing => true,
        UpdatePhase::Available => !dismissed,
        UpdatePhase::RestartRequired
        | UpdatePhase::InstallerReady
        | UpdatePhase::UpToDate
        | UpdatePhase::Unavailable
        | UpdatePhase::Failed(_) => !mac && !dismissed,
        UpdatePhase::Idle | UpdatePhase::Checking => false,
    }
}

pub(super) fn toast_model(phase: &UpdatePhase, facts: &ToastFacts<'_>) -> Option<ToastModel> {
    let version = facts.version.unwrap_or("A newer version");
    let model = |title, detail: String, actions| ToastModel {
        title,
        detail,
        busy: false,
        actions,
    };
    let later = ("Later", UpdateAction::Dismiss);
    Some(match (phase, facts.offer) {
        (UpdatePhase::Idle | UpdatePhase::Checking, _) => return None,
        (UpdatePhase::Available, Offer::Sparkle) => model(
            "Update available",
            String::from("A newer CresoEdit release is ready to install."),
            vec![later, ("Install and Relaunch", UpdateAction::Install)],
        ),
        (UpdatePhase::Available, Offer::Replace) => model(
            "Update available",
            format!("CresoEdit {version} is ready to download and install."),
            vec![later, ("Download and Install", UpdateAction::Install)],
        ),
        (UpdatePhase::Available, Offer::Setup) => model(
            "Update available",
            format!(
                "CresoEdit {version} is ready to download. Its signed setup program installs it when CresoEdit restarts."
            ),
            vec![later, ("Download", UpdateAction::Install)],
        ),
        (UpdatePhase::Available, Offer::Deb) => model(
            "Update available",
            format!("CresoEdit {version} is available as a .deb package."),
            vec![later, ("Download", UpdateAction::Install)],
        ),
        (UpdatePhase::Available, Offer::Pacman) => model(
            "Update available",
            format!("CresoEdit {version} is available as a pacman package."),
            vec![later, ("Download", UpdateAction::Install)],
        ),
        (UpdatePhase::Available, Offer::PackageManager) => model(
            "Update available",
            format!("CresoEdit {version} is available. Update it with your package manager."),
            vec![later, ("Release Notes", UpdateAction::OpenReleasePage)],
        ),
        (UpdatePhase::Available, Offer::ReleasePage) => model(
            "Update available",
            format!("CresoEdit {version} is available on the release page."),
            vec![later, ("Open Release Page", UpdateAction::OpenReleasePage)],
        ),
        (UpdatePhase::Installing, Offer::Sparkle) => ToastModel {
            title: "Installing update…",
            detail: String::from("Downloading and installing. CresoEdit will relaunch when ready."),
            busy: true,
            actions: Vec::new(),
        },
        (UpdatePhase::Installing, _) => ToastModel {
            title: "Downloading update…",
            detail: format!("Downloading and verifying CresoEdit {version}."),
            busy: true,
            actions: Vec::new(),
        },
        (UpdatePhase::RestartRequired, Offer::Setup) => model(
            "Update ready",
            format!(
                "Restart CresoEdit to install version {version}. If a step fails, the current version stays."
            ),
            vec![later, ("Restart and Install", UpdateAction::Restart)],
        ),
        (UpdatePhase::RestartRequired, _) => model(
            "Update installed",
            format!("Restart CresoEdit to use version {version}."),
            vec![later, ("Restart", UpdateAction::Restart)],
        ),
        (UpdatePhase::InstallerReady, _) => downloaded_model(facts),
        (UpdatePhase::UpToDate, _) => model(
            "You are up to date",
            format!("CresoEdit {} is the latest version.", facts.current),
            vec![("OK", UpdateAction::Dismiss)],
        ),
        (UpdatePhase::Unavailable, _) => model(
            "Updates not available yet",
            String::from(
                "CresoEdit for Windows does not update itself yet. New versions are on the release page.",
            ),
            vec![
                ("OK", UpdateAction::Dismiss),
                ("Open Release Page", UpdateAction::OpenReleasePage),
            ],
        ),
        (UpdatePhase::Failed(message), _) => model(
            "Update failed",
            message.clone(),
            vec![("OK", UpdateAction::Dismiss)],
        ),
    })
}

/// The toast for a downloaded package that the system has to install.
fn downloaded_model(facts: &ToastFacts<'_>) -> ToastModel {
    let copy = ("Copy Command", UpdateAction::CopyInstallCommand);
    // Arch has no installer that opens package files, so only the command helps.
    let (detail, actions) = if facts.offer == Offer::Pacman {
        (
            facts.command.map_or_else(
                || String::from("Install the package with pacman -U."),
                |command| format!("Install it in a terminal: {command}"),
            ),
            vec![("Later", UpdateAction::Dismiss), copy],
        )
    } else {
        (
            facts.command.map_or_else(
                || String::from("Open the package with the system's installer."),
                |command| format!("Open it with the system's installer, or run: {command}"),
            ),
            vec![copy, ("Open Installer", UpdateAction::OpenInstaller)],
        )
    };
    ToastModel {
        title: "Update downloaded",
        detail,
        busy: false,
        actions,
    }
}

/// App-update toast card (caller positions it in the corner stack).
pub(crate) fn render_toast_card(cx: &App) -> Option<impl IntoElement> {
    let state = cx.try_global::<UpdateState>()?;
    if !toast_is_visible(&state.phase, state.dismissed, cfg!(target_os = "macos")) {
        return None;
    }
    let model = state.toast()?;
    let theme = cx.theme();
    let fg = theme.popover_foreground;
    let muted = theme.muted_foreground;
    let hover = theme.secondary_hover;
    let mut card = div()
        .id("update-toast")
        .occlude()
        .w(rems(TOAST_WIDTH_REMS))
        .flex()
        .flex_col()
        .gap_2()
        .p_3()
        .rounded_lg()
        .border_1()
        .border_color(theme.border)
        .bg(theme.popover)
        .text_color(fg)
        .shadow_lg()
        .on_scroll(|_, _, cx| cx.stop_propagation())
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
        .on_click(|_, _, cx| cx.stop_propagation())
        .child(toast_header(&model, fg, muted, hover));
    if !model.actions.is_empty() {
        let primary = (theme.primary, theme.primary_foreground);
        let secondary = (theme.secondary, theme.secondary_foreground);
        card = card.child(toast_actions(&model.actions, primary, secondary, hover));
    }
    Some(card)
}

fn toast_header(model: &ToastModel, fg: Hsla, muted: Hsla, hover: Hsla) -> Div {
    let mut title_row = div().flex().flex_row().items_center().gap_1p5();
    if model.busy {
        title_row = title_row.child(Spinner::new().xsmall().color(muted));
    }
    title_row = title_row.child(
        div()
            .text_sm()
            .font_weight(FontWeight::SEMIBOLD)
            .child(model.title),
    );

    let mut header = div()
        .flex()
        .flex_row()
        .items_start()
        .justify_between()
        .gap_2()
        .child(
            div()
                .flex()
                .flex_col()
                .gap_0p5()
                .flex_1()
                .min_w(px(0.0))
                .child(title_row)
                .child(
                    div()
                        .text_xs()
                        .text_color(muted)
                        .child(model.detail.clone()),
                ),
        );
    if !model.busy {
        header = header.child(
            div()
                .id("update-toast-dismiss")
                .px_1()
                .rounded_sm()
                .cursor_pointer()
                .text_xs()
                .text_color(muted)
                .hover(move |s| s.bg(hover).text_color(fg))
                .on_click(|_, _, cx| {
                    cx.stop_propagation();
                    run_action(UpdateAction::Dismiss, cx);
                })
                .child("×"),
        );
    }
    header
}

/// The buttons of the toast: the last one in the main color, the others quiet.
fn toast_actions(
    actions: &[(&'static str, UpdateAction)],
    primary: (Hsla, Hsla),
    secondary: (Hsla, Hsla),
    hover: Hsla,
) -> Div {
    let last = actions.len().saturating_sub(1);
    let mut row = div().flex().flex_row().justify_end().gap_1p5();
    for (index, (label, action)) in actions.iter().copied().enumerate() {
        let is_main = index == last && action != UpdateAction::Dismiss;
        let (bg, fg) = if is_main { primary } else { secondary };
        let mut button = div()
            .id(("update-toast-action", index))
            .px_2p5()
            .py_1()
            .rounded_sm()
            .cursor_pointer()
            .text_xs()
            .bg(bg)
            .text_color(fg)
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                run_action(action, cx);
            })
            .child(label);
        if !is_main {
            button = button.hover(move |s| s.bg(hover));
        }
        row = row.child(button);
    }
    row
}

#[cfg(test)]
mod tests;
