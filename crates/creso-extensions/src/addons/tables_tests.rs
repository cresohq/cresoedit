use tempfile::tempdir;

use super::package::{Package, parse_manifest};
use super::tests::archive;
use super::{AddonError, AddonKind, AddonRuntime, AddonStore, TABLES};

const MANIFEST: &str = include_str!("../../../../extensions/tables/extension.toml");

fn store(dir: &std::path::Path) -> AddonStore {
    AddonStore {
        directory: dir.to_owned(),
        bundled_color: None,
    }
}

#[test]
fn the_tables_package_holds_only_its_manifest() -> Result<(), AddonError> {
    let manifest = parse_manifest(MANIFEST)?;
    assert_eq!(manifest.id, TABLES);
    assert_eq!(manifest.kind, AddonKind::Tables);
    assert!(!manifest.kind.is_native() && manifest.compatible());
    let package = Package::read(&archive(MANIFEST, None)?)?;
    assert!(matches!(package.activate(None)?, AddonRuntime::Tables));
    assert!(matches!(
        Package::read(&archive(MANIFEST, Some(("plugin", b"#!/bin/sh\n")))?),
        Err(AddonError::Invalid(_))
    ));
    Ok(())
}

#[test]
fn tables_manifests_are_strict() {
    for invalid in [
        MANIFEST.replace(TABLES, "example.tables"),
        MANIFEST.replace("kind = \"tables\"", "kind = \"editor\""),
        format!("{MANIFEST}platform = \"macos-aarch64\"\n"),
        format!("{MANIFEST}\n[[commands]]\nid = \"x\"\nlabel = \"X\"\n"),
    ] {
        assert!(parse_manifest(&invalid).is_err(), "{invalid}");
    }
    let newer = MANIFEST.replace("api_version = 1", "api_version = 2");
    assert!(parse_manifest(&newer).is_ok_and(|manifest| !manifest.compatible()));
}

#[test]
fn installing_without_native_trust_turns_the_editor_on_until_disabled() -> Result<(), AddonError> {
    let dir = tempdir()?;
    let store = store(dir.path());
    store.install_archive(&archive(MANIFEST, None)?, None, false)?;
    let enabled = |store: &AddonStore| -> Result<bool, AddonError> {
        Ok(store.inventory()?.installed.iter().any(|addon| {
            addon.manifest.id == TABLES && matches!(addon.runtime, Some(AddonRuntime::Tables))
        }))
    };
    assert!(enabled(&store)?);
    store.set_enabled(TABLES, false)?;
    assert!(!enabled(&store)?);
    store.set_enabled(TABLES, true)?;
    assert!(enabled(&store)?);
    store.remove(TABLES)?;
    assert!(!enabled(&store)?);
    Ok(())
}
