use std::error::Error;

use super::*;

fn standalone() -> CliInstall {
    CliInstall::Standalone(PathBuf::from("/home/me/.local/bin/cresocli"))
}

#[test]
fn tells_only_about_newer_releases() {
    let install = standalone();
    assert_eq!(notice("5.0.0", &Version::new(5, 0, 0), &install), None);
    assert_eq!(notice("5.0.0", &Version::new(4, 9, 9), &install), None);
    assert_eq!(
        notice("5.0.0", &Version::new(5, 10, 0), &install).as_deref(),
        Some(
            "[update] cresocli 5.10.0 is available (this is 5.0.0). Run `cresocli update` to install it."
        )
    );
}

#[test]
fn names_the_command_that_fits_the_installation() {
    assert!(how_to_update(&CliInstall::Homebrew).contains("brew upgrade cresocli"));
    assert!(how_to_update(&CliInstall::Cargo).contains("cargo install"));
    assert!(how_to_update(&CliInstall::System).contains("package manager"));
}

#[test]
fn the_last_check_survives_a_restart() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("state").join(CHECK_FILE);
    assert_eq!(LastCheck::read(&path), None);
    for latest in [Some(Version::new(5, 1, 0)), None] {
        let check = LastCheck {
            time: 1_000,
            latest,
        };
        check.write(&path)?;
        assert_eq!(LastCheck::read(&path), Some(check));
    }
    assert_eq!(LastCheck::parse("soon\n5.1.0"), None);
    Ok(())
}

#[test]
fn a_notice_is_shown_once_per_chat() -> Result<(), Box<dyn Error>> {
    let (tx, rx) = mpsc::channel();
    tx.send(String::from("new"))?;
    let mut check = UpdateCheck {
        known: Some(String::from("known")),
        found: Some(rx),
    };
    assert_eq!(check.found_meanwhile(), None);
    check.known = None;
    assert_eq!(check.found_meanwhile().as_deref(), Some("new"));
    Ok(())
}
