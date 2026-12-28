//! The update toast in the corner of the window: what it says and offers in each phase.

use creso_kit::component::{ActiveTheme, Sizable, spinner::Spinner};
use creso_kit::{
    App, ClickEvent, IntoElement, ParentElement, StatefulInteractiveElement, Styled, Window, div,
};

use super::linux::Offer;
use super::{UpdatePhase, UpdateState, run_action};
use crate::workspace::toast_card::{action_button, close_button, toast_card};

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

const fn model(
    title: &'static str,
    detail: String,
    actions: Vec<(&'static str, UpdateAction)>,
) -> ToastModel {
    ToastModel {
        title,
        detail,
        busy: false,
        actions,
    }
}

fn available_model(offer: Offer, version: &str) -> ToastModel {
    let (detail, label, action) = match offer {
        Offer::Sparkle => (
            String::from(tr!("updater.toast.a_newer_cresoedit_release_is_ready")),
            tr!("updater.toast.install_and_relaunch"),
            UpdateAction::Install,
        ),
        Offer::Replace => (
            tr!("updater.toast.cresoedit_is_ready_to_download_and", version),
            tr!("updater.toast.download_and_install"),
            UpdateAction::Install,
        ),
        Offer::Setup => (
            tr!("updater.toast.cresoedit_is_ready_to_download_its", version),
            tr!("updater.toast.download"),
            UpdateAction::Install,
        ),
        Offer::Deb => (
            tr!("updater.toast.cresoedit_is_available_as_a_deb", version),
            tr!("updater.toast.download"),
            UpdateAction::Install,
        ),
        Offer::Pacman => (
            tr!("updater.toast.cresoedit_is_available_as_a_pacman", version),
            tr!("updater.toast.download"),
            UpdateAction::Install,
        ),
        Offer::PackageManager => (
            tr!(
                "updater.toast.cresoedit_is_available_update_it_with",
                version
            ),
            tr!("updater.toast.release_notes"),
            UpdateAction::OpenReleasePage,
        ),
        Offer::ReleasePage => (
            tr!(
                "updater.toast.cresoedit_is_available_on_the_release",
                version
            ),
            tr!("updater.toast.open_release_page"),
            UpdateAction::OpenReleasePage,
        ),
    };
    let later = (tr!("common.later"), UpdateAction::Dismiss);
    model(
        tr!("updater.toast.update_available"),
        detail,
        vec![later, (label, action)],
    )
}

pub(super) fn toast_model(phase: &UpdatePhase, facts: &ToastFacts<'_>) -> Option<ToastModel> {
    let version = facts
        .version
        .unwrap_or_else(|| tr!("updater.toast.a_newer_version"));
    let later = (tr!("common.later"), UpdateAction::Dismiss);
    Some(match (phase, facts.offer) {
        (UpdatePhase::Idle | UpdatePhase::Checking, _) => return None,
        (UpdatePhase::Available, offer) => available_model(offer, version),
        (UpdatePhase::Installing, Offer::Sparkle) => ToastModel {
            title: tr!("updater.toast.installing_update"),
            detail: String::from(tr!("updater.toast.downloading_and_installing_cresoedit")),
            busy: true,
            actions: Vec::new(),
        },
        (UpdatePhase::Installing, _) => ToastModel {
            title: tr!("updater.toast.downloading_update"),
            detail: tr!("updater.toast.downloading_and_verifying_cresoedit", version),
            busy: true,
            actions: Vec::new(),
        },
        (UpdatePhase::RestartRequired, Offer::Setup) => model(
            tr!("updater.toast.update_ready"),
            tr!(
                "updater.toast.restart_cresoedit_to_install_version",
                version
            ),
            vec![
                later,
                (
                    tr!("updater.toast.restart_and_install"),
                    UpdateAction::Restart,
                ),
            ],
        ),
        (UpdatePhase::RestartRequired, _) => model(
            tr!("updater.toast.update_installed"),
            tr!("updater.toast.restart_cresoedit_to_use_version", version),
            vec![later, (tr!("updater.toast.restart"), UpdateAction::Restart)],
        ),
        (UpdatePhase::InstallerReady, _) => downloaded_model(facts),
        (UpdatePhase::UpToDate, _) => model(
            tr!("updater.toast.you_are_up_to_date"),
            tr!(
                "updater.toast.cresoedit_is_the_latest_version",
                current = facts.current
            ),
            vec![(tr!("common.ok"), UpdateAction::Dismiss)],
        ),
        (UpdatePhase::Unavailable, _) => model(
            tr!("updater.toast.updates_not_available_yet"),
            String::from(tr!("updater.toast.cresoedit_for_windows_does_not_update")),
            vec![
                (tr!("common.ok"), UpdateAction::Dismiss),
                (
                    tr!("updater.toast.open_release_page"),
                    UpdateAction::OpenReleasePage,
                ),
            ],
        ),
        (UpdatePhase::Failed(message), _) => model(
            tr!("updater.toast.update_failed"),
            message.clone(),
            vec![(tr!("common.ok"), UpdateAction::Dismiss)],
        ),
    })
}

/// The toast for a downloaded package that the system has to install.
fn downloaded_model(facts: &ToastFacts<'_>) -> ToastModel {
    let copy = (
        tr!("updater.toast.copy_command"),
        UpdateAction::CopyInstallCommand,
    );
    // Arch has no installer that opens package files, so only the command helps.
    let (detail, actions) = if facts.offer == Offer::Pacman {
        (
            facts.command.map_or_else(
                || String::from(tr!("updater.toast.install_the_package_with_pacman_u")),
                |command| tr!("updater.toast.install_it_in_a_terminal", command),
            ),
            vec![(tr!("common.later"), UpdateAction::Dismiss), copy],
        )
    } else {
        (
            facts.command.map_or_else(
                || String::from(tr!("updater.toast.open_the_package_with_the_systems")),
                |command| tr!("updater.toast.open_it_with_the_systems_installer", command),
            ),
            vec![
                copy,
                (
                    tr!("updater.toast.open_installer"),
                    UpdateAction::OpenInstaller,
                ),
            ],
        )
    };
    ToastModel {
        title: tr!("updater.toast.update_downloaded"),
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
    let title = div()
        .flex()
        .flex_row()
        .items_center()
        .gap_1p5()
        .children(
            model
                .busy
                .then(|| Spinner::new().xsmall().color(cx.theme().muted_foreground)),
        )
        .child(model.title);
    let on_click = |action| {
        move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
            cx.stop_propagation();
            run_action(action, cx);
        }
    };
    let close = (!model.busy).then(|| {
        close_button("update-toast-dismiss", cx).on_click(on_click(UpdateAction::Dismiss))
    });
    let last = model.actions.len().saturating_sub(1);
    let actions = model
        .actions
        .iter()
        .enumerate()
        .map(|(index, (label, action))| {
            let is_main = index == last && *action != UpdateAction::Dismiss;
            action_button(("update-toast-action", index), label, is_main, cx)
                .on_click(on_click(*action))
        })
        .collect();
    Some(toast_card(
        "update-toast",
        title,
        model.detail,
        close,
        actions,
        cx,
    ))
}

#[cfg(test)]
mod tests;
