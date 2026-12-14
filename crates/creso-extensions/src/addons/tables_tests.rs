use tempfile::tempdir;

use super::package::{Package, parse_manifest};
use super::tests::archive;
use super::{AddonError, AddonKind, AddonRuntime, AddonStore, Incompatibility, TABLES};

/// The current package: a session extension with editors for shared buffers and workbooks.
const MANIFEST: &str = include_str!("../../../../extensions/tables/extension.toml");
/// Early packages turned on a table grid built into the editor.
const RETIRED: &str = r#"id = "creso.tables"
name = "Creso Tables"
description = "Edit delimited files."
version = "1.0.0"
api_version = 1
kind = "tables"
"#;

fn store(dir: &std::path::Path) -> AddonStore {
    AddonStore {
        directory: dir.to_owned(),
        bundled_color: None,
    }
}

#[test]
fn tables_contributes_two_regular_editors() -> Result<(), AddonError> {
    let text = MANIFEST.replace("linux-x86_64", &super::host_platform());
    let manifest = parse_manifest(&text)?;
    assert_eq!(manifest.id, TABLES);
    assert_eq!(manifest.kind, AddonKind::Extension);
    assert!(manifest.compatible());
    let [table, book] = manifest.editors.as_slice() else {
        return Err(AddonError::Invalid("expected two editors"));
    };
    assert!(table.text_buffer && table.default && !table.binary);
    assert!(!book.text_buffer && book.default && !book.binary);
    assert_eq!(table.extensions, ["csv", "tsv", "tab"]);
    assert_eq!(book.extensions, ["xlsx", "xlsm", "xls"]);
    let package = Package::read(&archive(&text, Some(("plugin", b"\x7fELF")))?)?;
    assert!(matches!(
        package.activate(None)?,
        AddonRuntime::Extension(_)
    ));
    // Without its executable, the package is rejected.
    assert!(Package::read(&archive(&text, None)?).is_err());
    Ok(())
}

#[test]
fn early_tables_packages_are_retired() -> Result<(), AddonError> {
    let manifest = parse_manifest(RETIRED)?;
    assert_eq!(manifest.incompatibility(), Some(Incompatibility::Retired));
    let package = Package::read(&archive(RETIRED, None)?)?;
    assert!(matches!(
        package.check_compatibility(),
        Err(AddonError::Retired)
    ));
    assert!(matches!(package.activate(None), Err(AddonError::Retired)));
    // Only the Creso Tables ID may use the old kind.
    assert!(parse_manifest(&RETIRED.replace(TABLES, "example.hex")).is_err());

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
        dir.path().join(format!("{TABLES}.zip")),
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
        dir.path().join(format!("{TABLES}.zip")),
        archive(RETIRED, None)?,
    )?;
    let store = store(dir.path());
    let inventory = store.inventory()?;
    assert!(inventory.installed.is_empty());
    assert!(
        inventory
            .errors
            .iter()
            .any(|error| error.starts_with(TABLES) && error.contains("no longer supported"))
    );
    assert!(dir.path().join(format!("{TABLES}.zip")).exists());
    store.remove(TABLES)?;
    assert_eq!(store.inventory()?.errors, Vec::<String>::new());
    Ok(())
}
