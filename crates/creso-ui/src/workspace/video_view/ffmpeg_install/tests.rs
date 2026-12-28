use std::path::PathBuf;

use creso_core::formatter::install::install_spec;
use creso_core::tool_install::InstallError;
use creso_kit::{AppContext as _, TestAppContext};
use creso_media::install::InstallOption;

use super::super::{Phase, VideoView};
use super::FfmpegReady;
use super::state::{InstallPhase, InstallState};

/// An offer on a machine with Homebrew (the package does not matter here).
fn ready() -> Result<InstallState, &'static str> {
    let mut state = InstallState::new();
    assert_eq!(*state.phase(), InstallPhase::Checking);
    assert!(state.start().is_none(), "nothing to run before the check");
    state.checked(Some(InstallOption::Automatic {
        spec: install_spec("ruff").ok_or("ruff")?,
        program: PathBuf::from("/bin/brew"),
    }));
    assert_eq!(*state.phase(), InstallPhase::Ready);
    Ok(state)
}

fn failed(text: &str) -> InstallError {
    InstallError::Failed(text.to_owned())
}

#[test]
fn an_install_runs_once_and_ends_installed() -> Result<(), &'static str> {
    let mut state = ready()?;
    assert_eq!(state.installer_name(), Some("Homebrew"));
    let program = state.start().map(|(_, program)| program);
    assert_eq!(program, Some(PathBuf::from("/bin/brew")));
    assert_eq!(*state.phase(), InstallPhase::Installing);
    assert!(state.start().is_none(), "a second click starts nothing");
    assert!(!state.retry());
    state.finished(Ok(()));
    assert_eq!(*state.phase(), InstallPhase::Installed);
    Ok(())
}

#[test]
fn a_failed_install_can_be_tried_again() -> Result<(), &'static str> {
    let mut state = ready()?;
    assert!(state.start().is_some());
    state.finished(Err(failed("Error: no bottle")));
    assert_eq!(
        *state.phase(),
        InstallPhase::Failed(String::from("Error: no bottle"))
    );
    assert_eq!(state.command_line().as_deref(), Some("brew install ruff"));
    assert!(state.start().is_some());
    assert_eq!(*state.phase(), InstallPhase::Installing);
    Ok(())
}

#[test]
fn a_cancelled_install_is_offered_again() -> Result<(), &'static str> {
    let mut state = ready()?;
    assert!(!state.cancel(), "nothing runs yet");
    for result in [InstallError::Cancelled, failed("interrupted")] {
        assert!(state.start().is_some());
        assert!(state.cancel());
        assert_eq!(*state.phase(), InstallPhase::Cancelling);
        assert!(!state.cancel());
        state.finished(Err(result));
        assert_eq!(*state.phase(), InstallPhase::Ready);
    }
    // The install was done before the cancel reached it.
    assert!(state.start().is_some());
    assert!(state.cancel());
    state.finished(Ok(()));
    assert_eq!(*state.phase(), InstallPhase::Installed);
    Ok(())
}

#[test]
fn retry_after_a_manual_install_checks_again() {
    let manual = || {
        Some(InstallOption::Manual {
            command: Some("sudo apt install ffmpeg"),
        })
    };
    let mut state = InstallState::new();
    state.checked(manual());
    assert_eq!(*state.phase(), InstallPhase::Manual);
    assert_eq!(state.installer_name(), None);
    assert_eq!(
        state.command_line().as_deref(),
        Some("sudo apt install ffmpeg")
    );
    assert!(state.start().is_none(), "CresoEdit never runs sudo");
    assert!(state.retry());
    assert!(!state.retry(), "already checking");
    state.checked(manual());
    assert_eq!(*state.phase(), InstallPhase::Manual);
    assert!(state.retry());
    state.checked(None);
    assert_eq!(*state.phase(), InstallPhase::Installed);
}

/// Every tab without `FFmpeg` starts over once one of them installed it; others stay.
#[creso_kit::test]
fn tabs_without_ffmpeg_start_over_when_it_is_there(cx: &mut TestAppContext) {
    let [missing, also_missing, unreadable] = ["a.mp4", "b.mp4", "c.mp4"]
        .map(|path| cx.new(|cx| VideoView::new(PathBuf::from(path), false, cx)));
    for view in [&missing, &also_missing] {
        view.update(cx, |view, cx| {
            view.fail(&creso_media::MediaError::ToolMissing, cx);
            assert!(matches!(view.phase, Phase::MissingFfmpeg(_)));
        });
    }
    unreadable.update(cx, |view, cx| {
        view.fail(&creso_media::MediaError::NoStreams, cx);
        assert!(matches!(view.phase, Phase::Failed(_)));
    });
    cx.update(|cx| cx.set_global(FfmpegReady));
    for view in [&missing, &also_missing] {
        view.read_with(cx, |view, _| {
            assert_eq!(view.phase, Phase::Idle);
            assert!(view.ffmpeg_ready.is_none());
        });
    }
    unreadable.read_with(cx, |view, _| {
        assert!(matches!(view.phase, Phase::Failed(_)));
    });
}

/// The buttons in a window, with a script in place of the package manager.
#[cfg(unix)]
mod clicks {
    use std::cell::Cell;
    use std::path::PathBuf;
    use std::rc::Rc;

    use creso_core::tool_install::{InstallCancel, InstallSpec, Installer};
    use creso_kit::{Entity, Modifiers, TestAppContext, VisualTestContext};
    use creso_media::install::InstallOption;

    use super::super::state::{InstallPhase, InstallState};
    use super::super::{FfmpegInstall, FfmpegReady};

    /// `sh -c …` stands in for the package manager.
    const FAILS: InstallSpec = spec(
        &["creso-no-such-tool"],
        &["-c", "echo 'Error: no bottle' >&2; exit 1"],
    );
    /// Its tool is there, as after an install.
    const WORKS: InstallSpec = spec(&["sh"], &["-c", "exit 0"]);

    const fn spec(tools: &'static [&'static str], args: &'static [&'static str]) -> InstallSpec {
        InstallSpec {
            tools,
            package: "FFmpeg",
            installer: Installer::Homebrew,
            args,
            docs_url: "https://ffmpeg.org",
        }
    }

    fn state(spec: &'static InstallSpec) -> InstallState {
        let mut state = InstallState::new();
        state.checked(Some(InstallOption::Automatic {
            spec,
            program: PathBuf::from("/bin/sh"),
        }));
        state
    }

    fn click(selector: &'static str, cx: &mut VisualTestContext) {
        let bounds = cx.debug_bounds(selector);
        assert!(bounds.is_some(), "no button {selector}");
        if let Some(bounds) = bounds {
            cx.simulate_click(bounds.center(), Modifiers::default());
        }
        cx.run_until_parked();
    }

    fn phase(offer: &Entity<FfmpegInstall>, cx: &VisualTestContext) -> InstallPhase {
        offer.read_with(cx, |offer, _| offer.state.phase().clone())
    }

    #[creso_kit::test]
    fn try_again_after_a_failure_installs(cx: &mut TestAppContext) {
        let ready = Rc::new(Cell::new(0));
        let _subscription = cx.update(|cx| {
            creso_kit::component::init(cx);
            let ready = Rc::clone(&ready);
            cx.observe_global::<FfmpegReady>(move |_| ready.set(ready.get() + 1))
        });
        let (offer, cx) = cx.add_window_view(|_, cx| {
            let mut offer = FfmpegInstall::new(PathBuf::from("a.mp4"), cx);
            offer.task = None;
            offer.state = state(&FAILS);
            offer
        });
        cx.run_until_parked();
        click("ffmpeg-install-run", cx);
        assert_eq!(
            phase(&offer, cx),
            InstallPhase::Failed(String::from("Error: no bottle"))
        );
        assert_eq!(ready.get(), 0);

        offer.update(cx, |offer, cx| {
            offer.state = state(&WORKS);
            cx.notify();
        });
        cx.run_until_parked();
        click("ffmpeg-install-run", cx);
        assert_eq!(phase(&offer, cx), InstallPhase::Installed);
        assert_eq!(ready.get(), 1);
    }

    #[creso_kit::test]
    fn cancel_and_closing_the_tab_stop_the_install(cx: &mut TestAppContext) {
        cx.update(creso_kit::component::init);
        let cancel = InstallCancel::new();
        let (offer, cx) = cx.add_window_view(|_, cx| {
            let mut offer = FfmpegInstall::new(PathBuf::from("a.mp4"), cx);
            // An install in flight, without a process.
            offer.task = None;
            offer.state = state(&WORKS);
            assert!(offer.state.start().is_some());
            offer.cancel = Some(cancel.clone());
            offer
        });
        cx.run_until_parked();
        click("ffmpeg-install-cancel", cx);
        assert_eq!(phase(&offer, cx), InstallPhase::Cancelling);
        assert!(cancel.is_cancelled());

        let closed = InstallCancel::new();
        let tab = cx.update(|_, cx| {
            use creso_kit::AppContext as _;
            cx.new(|cx| {
                let mut offer = FfmpegInstall::new(PathBuf::from("b.mp4"), cx);
                offer.cancel = Some(closed.clone());
                offer
            })
        });
        // Released like a closed tab's view: at the end of the update that drops it.
        cx.update(move |_, _| drop(tab));
        assert!(closed.is_cancelled());
    }
}
