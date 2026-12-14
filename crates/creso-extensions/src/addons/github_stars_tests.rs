use tempfile::tempdir;

use super::package::{Package, parse_manifest};
use super::tests::archive;
use super::{AddonError, AddonKind, AddonRuntime, AddonStore, GITHUB_STARS, Incompatibility};

/// The current package: a session extension with a status view.
const MANIFEST: &str = include_str!("../../../../extensions/github-stars/extension.toml");
/// Early packages turned on a star count built into the editor.
const RETIRED: &str = r#"id = "creso.github-stars"
name = "GitHub Stars"
description = "Shows the star count."
version = "1.0.0"
api_version = 1
kind = "github-stars"
"#;

fn store(dir: &std::path::Path) -> AddonStore {
    AddonStore {
        directory: dir.to_owned(),
        bundled_color: None,
    }
}

#[test]
fn github_stars_is_a_regular_extension_with_a_status_view() -> Result<(), AddonError> {
    let text = MANIFEST.replace("linux-x86_64", &super::host_platform());
    let manifest = parse_manifest(&text)?;
    assert_eq!(manifest.id, GITHUB_STARS);
    assert_eq!(manifest.kind, AddonKind::Extension);
    assert!(manifest.compatible());
    assert!(manifest.environment.iter().any(|name| name == "HOME"));
    let [view] = manifest.views.as_slice() else {
        return Err(AddonError::Invalid("expected one view"));
    };
    assert_eq!(view.id, "stars");
    let package = Package::read(&archive(&text, Some(("plugin", b"\x7fELF")))?)?;
    let AddonRuntime::Extension(runtime) = package.activate(None)? else {
        return Err(AddonError::Invalid("expected an extension runtime"));
    };
    assert_eq!(runtime.views().len(), 1);
    // Without its executable, the package is rejected.
    assert!(Package::read(&archive(&text, None)?).is_err());
    Ok(())
}

#[test]
fn early_github_stars_packages_are_retired() -> Result<(), AddonError> {
    let manifest = parse_manifest(RETIRED)?;
    assert_eq!(manifest.incompatibility(), Some(Incompatibility::Retired));
    let package = Package::read(&archive(RETIRED, None)?)?;
    assert!(matches!(
        package.check_compatibility(),
        Err(AddonError::Retired)
    ));
    assert!(matches!(package.activate(None), Err(AddonError::Retired)));
    // Only the GitHub Stars ID may use the old kind.
    assert!(parse_manifest(&RETIRED.replace(GITHUB_STARS, "example.stars")).is_err());

    let dir = tempdir()?;
    let store = store(dir.path());
    assert!(matches!(
        store.install_archive(&archive(RETIRED, None)?, None, false),
        Err(AddonError::Retired)
    ));
    Ok(())
}

#[test]
fn native_release_can_replace_a_local_prototype_with_the_same_version() -> Result<(), AddonError> {
    let dir = tempdir()?;
    let store = store(dir.path());
    std::fs::write(
        dir.path().join(format!("{GITHUB_STARS}.zip")),
        archive(RETIRED, None)?,
    )?;
    let text =
        super::tests::first_release(MANIFEST)?.replace("linux-x86_64", &super::host_platform());
    let manifest = parse_manifest(&text)?;
    assert_eq!(parse_manifest(RETIRED)?.version, manifest.version);
    let bytes = archive(&text, Some(("plugin", b"\x7fELF")))?;
    store.install_archive(&bytes, Some(&manifest), true)?;
    let inventory = store.inventory()?;
    assert_eq!(inventory.errors, Vec::<String>::new());
    let [installed] = inventory.installed.as_slice() else {
        return Err(AddonError::Invalid("expected one installed extension"));
    };
    assert_eq!(installed.manifest, manifest);
    assert!(matches!(
        installed.runtime,
        Some(AddonRuntime::Extension(_))
    ));
    Ok(())
}

#[test]
fn an_installed_early_package_is_reported_and_can_be_removed() -> Result<(), AddonError> {
    let dir = tempdir()?;
    std::fs::write(
        dir.path().join(format!("{GITHUB_STARS}.zip")),
        archive(RETIRED, None)?,
    )?;
    let store = store(dir.path());
    let inventory = store.inventory()?;
    assert!(inventory.installed.is_empty());
    assert!(
        inventory
            .errors
            .iter()
            .any(|error| error.starts_with(GITHUB_STARS) && error.contains("no longer supported"))
    );
    // Nothing is deleted without asking; removing it is the user's choice.
    assert!(dir.path().join(format!("{GITHUB_STARS}.zip")).exists());
    store.remove(GITHUB_STARS)?;
    assert_eq!(store.inventory()?.errors, Vec::<String>::new());
    Ok(())
}
