//! GitHub Stars, Hex Editor and Creso Tables began as features built into the editor that an
//! early package turned on. Regular extensions replaced these packages under the same IDs.

use tempfile::tempdir;

use super::package::{Package, parse_manifest};
use super::tests::{archive, first_release};
use super::{
    AddonError, AddonRuntime, AddonStore, GITHUB_STARS, HEX_EDITOR, Incompatibility, TABLES,
};

struct Case {
    id: &'static str,
    /// The manifest of the early package.
    retired: &'static str,
    /// The manifest of the current package.
    current: &'static str,
    /// An ID that must not use the old kind.
    foreign_id: &'static str,
}

const CASES: [Case; 3] = [
    Case {
        id: GITHUB_STARS,
        retired: r#"id = "creso.github-stars"
name = "GitHub Stars"
description = "Shows the star count."
version = "1.0.0"
api_version = 1
kind = "github-stars"
"#,
        current: include_str!("../../../../extensions/github-stars/extension.toml"),
        foreign_id: "example.stars",
    },
    Case {
        id: HEX_EDITOR,
        retired: r#"id = "creso.hex-editor"
name = "Hex Editor"
description = "Inspect and edit the raw bytes of any file."
version = "1.0.0"
api_version = 1
kind = "hex-editor"
"#,
        current: include_str!("../../../../extensions/hex-editor/extension.toml"),
        foreign_id: "example.hex",
    },
    Case {
        id: TABLES,
        retired: r#"id = "creso.tables"
name = "Creso Tables"
description = "Edit delimited files."
version = "1.0.0"
api_version = 1
kind = "tables"
"#,
        current: include_str!("../../../../extensions/tables/extension.toml"),
        foreign_id: "example.hex",
    },
];

fn store(dir: &std::path::Path) -> AddonStore {
    AddonStore {
        directory: dir.to_owned(),
        bundled_color: None,
    }
}

#[test]
fn early_packages_are_retired() -> Result<(), AddonError> {
    for case in &CASES {
        let id = case.id;
        let manifest = parse_manifest(case.retired)?;
        assert_eq!(manifest.id, id);
        assert_eq!(
            manifest.incompatibility(),
            Some(Incompatibility::Retired),
            "{id}"
        );
        let bytes = archive(case.retired, None)?;
        let package = Package::read(&bytes)?;
        assert!(
            matches!(package.check_compatibility(), Err(AddonError::Retired)),
            "{id}"
        );
        assert!(
            matches!(package.activate(None), Err(AddonError::Retired)),
            "{id}"
        );
        // Only the extension's own ID may use the old kind.
        assert!(
            parse_manifest(&case.retired.replace(id, case.foreign_id)).is_err(),
            "{id}"
        );

        let dir = tempdir()?;
        assert!(
            matches!(
                store(dir.path()).install_archive(&bytes, None, false),
                Err(AddonError::Retired)
            ),
            "{id}"
        );
    }
    Ok(())
}

#[test]
fn native_releases_can_replace_a_local_prototype_with_the_same_version() -> Result<(), AddonError> {
    for case in &CASES {
        let id = case.id;
        let dir = tempdir()?;
        let store = store(dir.path());
        std::fs::write(
            dir.path().join(format!("{id}.zip")),
            archive(case.retired, None)?,
        )?;
        let text = first_release(case.current)?.replace("linux-x86_64", &super::host_platform());
        let manifest = parse_manifest(&text)?;
        assert_eq!(
            parse_manifest(case.retired)?.version,
            manifest.version,
            "{id}"
        );
        let bytes = archive(&text, Some(("plugin", b"\x7fELF")))?;
        store.install_archive(&bytes, Some(&manifest), true)?;
        let inventory = store.inventory()?;
        assert_eq!(inventory.errors, Vec::<String>::new(), "{id}");
        assert_eq!(inventory.installed.len(), 1, "{id}");
        for installed in &inventory.installed {
            assert_eq!(installed.manifest, manifest, "{id}");
            assert!(
                matches!(installed.runtime, Some(AddonRuntime::Extension(_))),
                "{id}"
            );
        }
    }
    Ok(())
}

#[test]
fn installed_early_packages_are_reported_and_can_be_removed() -> Result<(), AddonError> {
    for case in &CASES {
        let id = case.id;
        let dir = tempdir()?;
        let package = dir.path().join(format!("{id}.zip"));
        std::fs::write(&package, archive(case.retired, None)?)?;
        let store = store(dir.path());
        let inventory = store.inventory()?;
        assert!(inventory.installed.is_empty(), "{id}");
        assert!(
            inventory
                .incompatible
                .iter()
                .any(|manifest| manifest.id == id && !manifest.compatible()),
            "{id}"
        );
        // Nothing is deleted without asking; removing it is the user's choice.
        assert!(package.exists(), "{id}");
        store.remove(id)?;
        assert_eq!(store.inventory()?.errors, Vec::<String>::new(), "{id}");
    }
    Ok(())
}
