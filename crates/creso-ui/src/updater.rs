//! Sparkle-backed macOS updates with in-app UI (no OS-native update prompts).

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use gpui_kit::component::{ActiveTheme, Sizable, spinner::Spinner};
use gpui_kit::{
    App, BorrowAppContext, Div, FontWeight, Global, Hsla, InteractiveElement, IntoElement,
    MouseButton, ParentElement, StatefulInteractiveElement, Styled, div, px, relative, rems,
};
use thiserror::Error;
use tracing::{info, warn};

mod release_notes;

pub(crate) use release_notes::show_release_notes_on_launch;

gpui_kit::actions!(
    creso,
    [
        #[derive(Eq)]
        CheckForUpdates
    ]
);

/// Lifecycle of an in-app update check / install.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) enum UpdatePhase {
    #[default]
    Idle,
    Checking,
    /// A newer release is available; toast / settings can offer install.
    Available,
    Installing,
    UpToDate,
    Failed(String),
}

#[derive(Default)]
pub(crate) struct UpdateState {
    pub(crate) phase: UpdatePhase,
    /// User dismissed the corner toast for this session (manual check still shows it).
    dismissed: bool,
}

impl Global for UpdateState {}

/// Delay before the first automatic probe after launch.
const AUTO_CHECK_INITIAL_DELAY: Duration = Duration::from_secs(5);
/// Interval between automatic probes while CresoEdit stays open.
const AUTO_CHECK_INTERVAL: Duration = Duration::from_hours(1);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CheckKind {
    Automatic,
    Manual,
}

#[derive(Debug, Error)]
enum UpdateError {
    #[error("Install a CresoEdit release to use in-app updates.")]
    Unbundled,
    #[error("Could not run Sparkle: {0}")]
    Launch(#[from] std::io::Error),
    #[error("Sparkle exited with {status}. {detail}")]
    Sparkle {
        status: std::process::ExitStatus,
        detail: String,
    },
}

pub(crate) fn register(cx: &mut App) {
    cx.set_global(UpdateState::default());
    cx.on_action(|_: &CheckForUpdates, cx| start_check(cx, CheckKind::Manual));
    schedule_automatic_check(cx);
}

/// Starts a user-initiated update probe (Settings / menu).
pub(crate) fn check_now(cx: &mut App) {
    start_check(cx, CheckKind::Manual);
}

/// Returns whether the bottom-right update toast should be visible.
pub(crate) fn should_show_toast(cx: &App) -> bool {
    let state = cx.global::<UpdateState>();
    toast_is_visible(&state.phase, state.dismissed)
}

/// Corner toast stays up while an update is available (unless dismissed) or installing.
const fn toast_is_visible(phase: &UpdatePhase, dismissed: bool) -> bool {
    match phase {
        UpdatePhase::Available => !dismissed,
        // Keep progress feedback until Sparkle relaunches (or install fails).
        UpdatePhase::Installing => true,
        _ => false,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ToastCopy {
    title: &'static str,
    detail: &'static str,
}

const fn toast_copy(phase: &UpdatePhase) -> Option<ToastCopy> {
    match phase {
        UpdatePhase::Available => Some(ToastCopy {
            title: "Update available",
            detail: "A newer CresoEdit release is ready to install.",
        }),
        UpdatePhase::Installing => Some(ToastCopy {
            title: "Installing update…",
            detail: "Downloading and installing. CresoEdit will relaunch when ready.",
        }),
        _ => None,
    }
}

/// Hides the corner toast for this session without clearing the available state.
pub(crate) fn dismiss_toast(cx: &mut App) {
    cx.update_global::<UpdateState, _>(|state, _| {
        // Ignore dismiss while Sparkle is still installing.
        if matches!(state.phase, UpdatePhase::Installing) {
            return;
        }
        state.dismissed = true;
    });
}

/// App-update toast card (caller positions it in the corner stack).
pub(crate) fn render_toast_card(cx: &App) -> Option<impl IntoElement> {
    if !should_show_toast(cx) {
        return None;
    }
    let phase = cx.global::<UpdateState>().phase.clone();
    let copy = toast_copy(&phase)?;
    let installing = matches!(phase, UpdatePhase::Installing);
    let theme = cx.theme();
    let fg = theme.popover_foreground;
    let muted = theme.muted_foreground;
    let hover = theme.secondary_hover;
    let mut card = div()
        .id("update-toast")
        .occlude()
        .w(rems(20.0))
        .max_w(relative(0.92))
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
        .child(toast_header(copy, installing, fg, muted, hover));
    if !installing {
        card = card.child(toast_actions(
            theme.primary,
            theme.primary_foreground,
            theme.secondary,
            theme.secondary_foreground,
            hover,
        ));
    }
    Some(card)
}

fn toast_header(copy: ToastCopy, installing: bool, fg: Hsla, muted: Hsla, hover: Hsla) -> Div {
    let mut title_row = div().flex().flex_row().items_center().gap_1p5();
    if installing {
        title_row = title_row.child(Spinner::new().xsmall().color(muted));
    }
    title_row = title_row.child(
        div()
            .text_sm()
            .font_weight(FontWeight::SEMIBOLD)
            .child(copy.title),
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
                .child(div().text_xs().text_color(muted).child(copy.detail)),
        );
    if !installing {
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
                    dismiss_toast(cx);
                })
                .child("×"),
        );
    }
    header
}

fn toast_actions(
    primary: Hsla,
    primary_fg: Hsla,
    secondary: Hsla,
    secondary_fg: Hsla,
    hover: Hsla,
) -> Div {
    div()
        .flex()
        .flex_row()
        .justify_end()
        .gap_1p5()
        .child(
            div()
                .id("update-toast-later")
                .px_2p5()
                .py_1()
                .rounded_sm()
                .cursor_pointer()
                .text_xs()
                .bg(secondary)
                .text_color(secondary_fg)
                .hover(move |s| s.bg(hover))
                .on_click(|_, _, cx| {
                    cx.stop_propagation();
                    dismiss_toast(cx);
                })
                .child("Later"),
        )
        .child(
            div()
                .id("update-toast-install")
                .px_2p5()
                .py_1()
                .rounded_sm()
                .cursor_pointer()
                .text_xs()
                .bg(primary)
                .text_color(primary_fg)
                .on_click(|_, _, cx| {
                    cx.stop_propagation();
                    install_and_relaunch(cx);
                })
                .child("Install and Relaunch"),
        )
}

/// Downloads, installs, and relaunches via Sparkle (terminates this process).
pub(crate) fn install_and_relaunch(cx: &mut App) {
    if matches!(
        cx.global::<UpdateState>().phase,
        UpdatePhase::Installing | UpdatePhase::Checking
    ) {
        return;
    }
    set_phase(UpdatePhase::Installing, cx);
    let background = cx.background_executor().clone();
    cx.spawn(async move |cx| {
        let result = background
            .spawn(async { run_sparkle(SparkleMode::InstallAndRelaunch) })
            .await;
        cx.update(|cx| match result {
            Ok(_) => {
                // Sparkle should have terminated us; if we are still running, surface a hint.
                set_phase(
                    UpdatePhase::Failed(
                        "Update installer started. Quit CresoEdit if it does not relaunch."
                            .to_owned(),
                    ),
                    cx,
                );
            }
            Err(error) => {
                warn!(%error, "CresoEdit update install failed");
                set_phase(UpdatePhase::Failed(error.to_string()), cx);
            }
        });
    })
    .detach();
}

fn schedule_automatic_check(cx: &App) {
    cx.spawn(async move |cx| {
        let mut delay = AUTO_CHECK_INITIAL_DELAY;
        loop {
            cx.background_executor().timer(delay).await;
            delay = AUTO_CHECK_INTERVAL;
            cx.update(|cx| {
                if !cx.has_global::<crate::app_state::AppState>() {
                    return;
                }
                if !cx
                    .global::<crate::app_state::AppState>()
                    .config
                    .auto_check_updates
                {
                    return;
                }
                start_check(cx, CheckKind::Automatic);
            });
        }
    })
    .detach();
}

fn start_check(cx: &mut App, kind: CheckKind) {
    let phase = &cx.global::<UpdateState>().phase;
    if matches!(phase, UpdatePhase::Checking | UpdatePhase::Installing) {
        return;
    }
    // Keep an already-known update visible; no need to re-probe on the timer.
    if kind == CheckKind::Automatic && matches!(phase, UpdatePhase::Available) {
        return;
    }
    if kind == CheckKind::Manual {
        cx.update_global::<UpdateState, _>(|state, _| {
            state.dismissed = false;
        });
    }
    set_phase(UpdatePhase::Checking, cx);
    let background = cx.background_executor().clone();
    cx.spawn(async move |cx| {
        let result = background
            .spawn(async { run_sparkle(SparkleMode::Probe) })
            .await;
        cx.update(|cx| match result {
            Ok(true) => {
                info!("CresoEdit update available");
                set_phase(UpdatePhase::Available, cx);
            }
            
            Ok(false) => {
                if kind == CheckKind::Manual {
                    set_phase(UpdatePhase::UpToDate, cx);
                } else {
                    set_phase(UpdatePhase::Idle, cx);
                }
            }
            Err(UpdateError::Unbundled) if kind == CheckKind::Automatic => {
                set_phase(UpdatePhase::Idle, cx);
            }
            Err(error) => {
                if kind == CheckKind::Automatic {
                    warn!(%error, "Automatic CresoEdit update check failed");
                    set_phase(UpdatePhase::Idle, cx);
                } else {
                    warn!(%error, "CresoEdit update check failed");
                    set_phase(UpdatePhase::Failed(error.to_string()), cx);
                }
            }
        });
    })
    .detach();
}

fn set_phase(phase: UpdatePhase, cx: &mut App) {
    cx.update_global::<UpdateState, _>(|state, _| {
        state.phase = phase;
    });
}

#[derive(Debug, Clone, Copy)]
enum SparkleMode {
    Probe,
    InstallAndRelaunch,
}

#[expect(
    clippy::disallowed_methods,
    reason = "only called from background executor tasks or worker threads"
)]
fn run_sparkle(mode: SparkleMode) -> Result<bool, UpdateError> {
    let (sparkle, bundle) = sparkle_paths()?;
    let output = sparkle_command(&sparkle, &bundle, mode).output()?;
    match (mode, output.status.code()) {
        (SparkleMode::Probe, Some(4)) => Ok(false),
        (SparkleMode::Probe | SparkleMode::InstallAndRelaunch, Some(0)) => Ok(true),
        _ => Err(UpdateError::Sparkle {
            status: output.status,
            detail: String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        }),
    }
}

#[expect(
    clippy::disallowed_methods,
    reason = "only called from background executor tasks or worker threads"
)]
fn sparkle_paths() -> Result<(PathBuf, PathBuf), UpdateError> {
    let executable = std::env::current_exe()?;
    let bundle = executable
        .ancestors()
        .nth(3)
        .filter(|path| path.extension().is_some_and(|ext| ext == "app"))
        .ok_or(UpdateError::Unbundled)?;
    let sparkle = bundle.join("Contents/Helpers/sparkle.app/Contents/MacOS/sparkle");
    if !sparkle.is_file() {
        return Err(UpdateError::Unbundled);
    }
    Ok((sparkle, bundle.to_path_buf()))
}

fn sparkle_command(sparkle: &Path, bundle: &Path, mode: SparkleMode) -> Command {
    let mut command = Command::new(sparkle);
    command.args([
        "--user-agent-name",
        "CresoEdit",
        "--allow-major-upgrades",
        // Skip Sparkle's first-run permission prompt so automatic probes can proceed.
        "--grant-automatic-checks",
    ]);
    match mode {
        SparkleMode::Probe => {
            // Probing already checks immediately and Sparkle rejects combining the flags.
            command.arg("--probe");
        }
        SparkleMode::InstallAndRelaunch => {
            // No --defer-install: Sparkle terminates the app, installs, and relaunches.
            // --interactive only allows an authorization prompt when replacing a protected
            // install location — not Sparkle's update UI.
            command.args(["--check-immediately", "--interactive"]);
        }
    }
    command.arg(bundle);
    command
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sparkle_probe_passes_only_probe_compatible_options() {
        let command = sparkle_command(
            Path::new("sparkle"),
            Path::new("CresoEdit.app"),
            SparkleMode::Probe,
        );
        assert!(command.get_args().eq([
            "--user-agent-name",
            "CresoEdit",
            "--allow-major-upgrades",
            "--grant-automatic-checks",
            "--probe",
            "CresoEdit.app",
        ]));
    }

    #[test]
    fn sparkle_install_checks_immediately_and_allows_authorization() {
        let command = sparkle_command(
            Path::new("sparkle"),
            Path::new("CresoEdit.app"),
            SparkleMode::InstallAndRelaunch,
        );
        assert!(command.get_args().eq([
            "--user-agent-name",
            "CresoEdit",
            "--allow-major-upgrades",
            "--grant-automatic-checks",
            "--check-immediately",
            "--interactive",
            "CresoEdit.app",
        ]));
    }

    #[test]
    fn install_toast_stays_visible_even_if_previous_toast_was_dismissed() {
        assert!(toast_is_visible(&UpdatePhase::Installing, true));
        assert!(toast_is_visible(&UpdatePhase::Available, false));
        assert!(!toast_is_visible(&UpdatePhase::Available, true));
        assert!(!toast_is_visible(&UpdatePhase::Checking, false));
        assert!(!toast_is_visible(&UpdatePhase::Idle, false));
    }

    #[test]
    fn install_toast_copy_explains_wait_and_relaunch() {
        assert_eq!(
            toast_copy(&UpdatePhase::Installing),
            Some(ToastCopy {
                title: "Installing update…",
                detail: "Downloading and installing. CresoEdit will relaunch when ready.",
            })
        );
        assert!(toast_copy(&UpdatePhase::Available).is_some());
        assert!(toast_copy(&UpdatePhase::Idle).is_none());
    }
}
