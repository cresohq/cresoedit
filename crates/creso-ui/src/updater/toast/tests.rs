use super::*;

const fn facts(offer: Offer) -> ToastFacts<'static> {
    ToastFacts {
        offer,
        version: Some("2.3.0"),
        current: "2.1.0",
        command: Some("sudo apt install '/d/cresoedit_2.3.0_amd64.deb'"),
    }
}

fn labels(model: &ToastModel) -> Vec<&'static str> {
    model.actions.iter().map(|(label, _)| *label).collect()
}

#[test]
fn install_toast_stays_visible_even_if_previous_toast_was_dismissed() {
    for mac in [true, false] {
        assert!(toast_is_visible(&UpdatePhase::Installing, true, mac));
        assert!(toast_is_visible(&UpdatePhase::Available, false, mac));
        assert!(!toast_is_visible(&UpdatePhase::Available, true, mac));
        assert!(!toast_is_visible(&UpdatePhase::Checking, false, mac));
        assert!(!toast_is_visible(&UpdatePhase::Idle, false, mac));
    }
}

#[test]
fn only_linux_shows_results_as_toasts() {
    let failed = UpdatePhase::Failed(String::from("offline"));
    for phase in [
        &UpdatePhase::UpToDate,
        &UpdatePhase::Unavailable,
        &failed,
        &UpdatePhase::RestartRequired,
        &UpdatePhase::InstallerReady,
    ] {
        assert!(!toast_is_visible(phase, false, true), "{phase:?}");
        assert!(toast_is_visible(phase, false, false), "{phase:?}");
        assert!(!toast_is_visible(phase, true, false), "{phase:?}");
    }
}

#[test]
fn the_macos_toast_keeps_its_wording() {
    let sparkle = facts(Offer::Sparkle);
    assert_eq!(
        toast_model(&UpdatePhase::Available, &sparkle),
        Some(ToastModel {
            title: "Update available",
            detail: String::from("A newer CresoEdit release is ready to install."),
            busy: false,
            actions: vec![
                ("Later", UpdateAction::Dismiss),
                ("Install and Relaunch", UpdateAction::Install)
            ],
        })
    );
    assert_eq!(
        toast_model(&UpdatePhase::Installing, &sparkle),
        Some(ToastModel {
            title: "Installing update…",
            detail: String::from("Downloading and installing. CresoEdit will relaunch when ready."),
            busy: true,
            actions: Vec::new(),
        })
    );
    assert!(toast_model(&UpdatePhase::Idle, &sparkle).is_none());
    assert!(toast_model(&UpdatePhase::Checking, &sparkle).is_none());
}

#[test]
fn the_linux_offer_depends_on_the_package() -> Result<(), &'static str> {
    for (offer, button, action) in [
        (
            Offer::Replace,
            "Download and Install",
            UpdateAction::Install,
        ),
        (Offer::Deb, "Download", UpdateAction::Install),
        (Offer::Pacman, "Download", UpdateAction::Install),
        (
            Offer::PackageManager,
            "Release Notes",
            UpdateAction::OpenReleasePage,
        ),
        (
            Offer::ReleasePage,
            "Open Release Page",
            UpdateAction::OpenReleasePage,
        ),
    ] {
        let model = toast_model(&UpdatePhase::Available, &facts(offer)).ok_or("no toast")?;
        assert!(model.detail.contains("CresoEdit 2.3.0"), "{}", model.detail);
        assert_eq!(
            model.actions,
            [("Later", UpdateAction::Dismiss), (button, action)]
        );
    }
    Ok(())
}

#[test]
fn the_linux_toast_follows_the_install_to_its_end() -> Result<(), &'static str> {
    let replace = facts(Offer::Replace);
    let downloading = toast_model(&UpdatePhase::Installing, &replace).ok_or("no toast")?;
    assert!(downloading.busy);
    assert_eq!(labels(&downloading), Vec::<&str>::new());
    assert_eq!(downloading.title, "Downloading update…");

    let restart = toast_model(&UpdatePhase::RestartRequired, &replace).ok_or("no toast")?;
    assert_eq!(restart.detail, "Restart CresoEdit to use version 2.3.0.");
    assert_eq!(labels(&restart), ["Later", "Restart"]);

    let deb = toast_model(&UpdatePhase::InstallerReady, &facts(Offer::Deb)).ok_or("no toast")?;
    assert!(
        deb.detail
            .ends_with("run: sudo apt install '/d/cresoedit_2.3.0_amd64.deb'")
    );
    assert_eq!(labels(&deb), ["Copy Command", "Open Installer"]);

    let command = "sudo pacman -U '/d/cresoedit-2.3.0-1-x86_64.pkg.tar.zst'";
    let pacman = ToastFacts {
        command: Some(command),
        ..facts(Offer::Pacman)
    };
    let pacman = toast_model(&UpdatePhase::InstallerReady, &pacman).ok_or("no toast")?;
    assert!(pacman.detail.ends_with(command));
    assert_eq!(labels(&pacman), ["Later", "Copy Command"]);
    Ok(())
}

#[test]
fn a_manual_check_always_ends_with_an_answer() -> Result<(), &'static str> {
    let replace = facts(Offer::Replace);
    let current = toast_model(&UpdatePhase::UpToDate, &replace).ok_or("no toast")?;
    assert_eq!(current.detail, "CresoEdit 2.1.0 is the latest version.");
    assert_eq!(current.actions, [("OK", UpdateAction::Dismiss)]);

    let failed = UpdatePhase::Failed(String::from("Could not reach the update server"));
    let failure = toast_model(&failed, &replace).ok_or("no toast")?;
    assert_eq!(failure.title, "Update failed");
    assert_eq!(failure.detail, "Could not reach the update server");
    Ok(())
}

#[test]
fn a_distribution_package_is_sent_to_its_package_manager() -> Result<(), &'static str> {
    let model =
        toast_model(&UpdatePhase::Available, &facts(Offer::PackageManager)).ok_or("no toast")?;
    assert_eq!(
        model.detail,
        "CresoEdit 2.3.0 is available. Update it with your package manager."
    );
    assert!(
        model
            .actions
            .iter()
            .all(|(_, action)| !matches!(action, UpdateAction::Install | UpdateAction::Restart)),
        "{:?}",
        model.actions
    );
    Ok(())
}

#[test]
fn a_build_without_updates_answers_a_manual_check_without_an_error()
-> Result<(), Box<dyn std::error::Error>> {
    let model =
        toast_model(&UpdatePhase::Unavailable, &facts(Offer::ReleasePage)).ok_or("no toast")?;
    assert_eq!(model.title, "Updates not available yet");
    assert!(!model.title.contains("failed"));
    assert_eq!(labels(&model), ["OK", "Open Release Page"]);
    Ok(())
}
