use std::io::{Cursor, Write as _};

use tempfile::tempdir;
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

use super::package::Package;
use super::{AddonError, AddonKind, AddonRuntime, AddonStore, BUNDLED_COLOR_PICKER, COLOR_PICKER};

const PROVIDER: &[u8] = b"#!/bin/sh\nprintf '%s' '{\"type\":\"matches\",\"colors\":[]}'\n";

#[test]
fn bundled_addon_can_be_disabled_removed_and_reinstalled() -> Result<(), AddonError> {
    let dir = tempdir()?;
    let bundled = dir.path().join("color-picker.zip");
    std::fs::write(&bundled, archive(&manifest(), Some(("plugin", PROVIDER)))?)?;
    let store = AddonStore {
        directory: dir.path().join("addons"),
        bundled_color: Some(bundled),
    };
    assert!(
        store
            .inventory()?
            .installed
            .iter()
            .any(|addon| { matches!(addon.runtime, Some(AddonRuntime::ColorPicker(_))) })
    );
    store.set_enabled(COLOR_PICKER, false)?;
    assert!(
        !store
            .inventory()?
            .installed
            .iter()
            .any(|addon| addon.enabled)
    );
    store.remove(COLOR_PICKER)?;
    assert!(store.inventory()?.installed.is_empty());
    store.restore_color_picker()?;
    assert!(
        store
            .inventory()?
            .installed
            .iter()
            .any(|addon| addon.enabled)
    );
    Ok(())
}

/// Regression test for #226: executables lived in the system temp directory, which may be
/// `noexec` and is cleaned while the app runs.
#[test]
fn installed_executables_survive_a_temp_cleanup() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempdir()?;
    let bundled = dir.path().join("color-picker.zip");
    std::fs::write(&bundled, archive(&manifest(), Some(("plugin", PROVIDER)))?)?;
    let store = AddonStore {
        directory: dir.path().join("addons"),
        bundled_color: Some(bundled),
    };
    let provider = store
        .inventory()?
        .installed
        .into_iter()
        .find_map(|addon| match addon.runtime {
            Some(AddonRuntime::ColorPicker(provider)) => Some(provider),
            _ => None,
        })
        .ok_or("missing Color Picker")?;
    assert_eq!(provider.scan("#ffffff")?, Vec::new());
    let path = provider.0.path()?;
    let cache = dirs::cache_dir().ok_or("no cache directory")?;
    assert!(path.starts_with(cache.join("cresoedit").join("extension-bin")));
    let temp = std::env::temp_dir();
    if !cache.starts_with(&temp) {
        assert!(!path.starts_with(&temp));
    }
    // A cleaner deletes the file; the next start extracts it again from the installed archive.
    // (Spawned directly: macOS scans every new executable on its first start, which can take
    // longer than the color protocol's timeout on a busy machine.)
    std::fs::remove_file(&path)?;
    let mut command = provider.0.command()?;
    command.stdout(std::process::Stdio::null());
    assert!(provider.0.spawn(&mut command)?.wait()?.success());
    assert!(path.is_file());
    Ok(())
}

#[test]
fn failed_update_does_not_replace_installed_package() -> Result<(), AddonError> {
    let dir = tempdir()?;
    let store = AddonStore {
        directory: dir.path().to_owned(),
        bundled_color: None,
    };
    let update = archive(&manifest(), Some(("plugin", PROVIDER)))?;
    assert!(matches!(
        store.install_archive(&update, None, false),
        Err(AddonError::NativeTrustRequired)
    ));
    store.install_archive(&update, None, true)?;
    let path = store.marker(COLOR_PICKER, "zip");
    assert_eq!(std::fs::read(&path)?, update);

    let incompatible = archive(
        &manifest().replace("api_version = 2", "api_version = 9"),
        Some(("plugin", PROVIDER)),
    )?;
    assert!(matches!(
        store.install_archive(&incompatible, None, true),
        Err(AddonError::Incompatible(9))
    ));
    let bad_program = archive(&manifest(), Some(("plugin", b"#!/bin/sh\nexit 1\n")))?;
    assert!(store.install_archive(&bad_program, None, true).is_err());
    let manifest_only = archive(&manifest(), None)?;
    assert!(matches!(
        store.install_archive(&manifest_only, None, true),
        Err(AddonError::Invalid("missing executable payload"))
    ));
    let unexpected = archive(&manifest(), Some(("../out", PROVIDER)))?;
    assert!(matches!(
        store.install_archive(&unexpected, None, true),
        Err(AddonError::Invalid("unexpected archive entry"))
    ));
    assert_eq!(std::fs::read(path)?, update);
    Ok(())
}

#[test]
fn package_validates_manifest_and_payload_kind() -> Result<(), AddonError> {
    let manifest = manifest();
    let parsed = Package::read(&archive(&manifest, Some(("plugin", PROVIDER)))?)?;
    assert_eq!(parsed.manifest.id, COLOR_PICKER);
    assert_eq!(parsed.manifest.kind, AddonKind::ColorPicker);
    parsed.check_compatibility()?;

    let bad_manifest = manifest.replace(COLOR_PICKER, "creso.ColorPicker");
    assert!(matches!(
        Package::read(&archive(&bad_manifest, Some(("plugin", PROVIDER)))?),
        Err(AddonError::Field { field, .. }) if field == "id"
    ));
    assert!(matches!(
        Package::read(&archive(&manifest, Some(("plugin.wasm", b"wasm")))?),
        Err(AddonError::Invalid(
            "payload does not match the add-on kind"
        ))
    ));
    Ok(())
}

#[test]
fn catalog_manifest_mismatch_leaves_no_installed_package() -> Result<(), AddonError> {
    let dir = tempdir()?;
    let store = AddonStore {
        directory: dir.path().join("addons"),
        bundled_color: None,
    };
    let manifest = manifest();
    let bytes = archive(&manifest, Some(("plugin", PROVIDER)))?;
    let mut expected = super::package::parse_manifest(&manifest)?;
    expected.name.push_str(" from catalog");

    assert!(matches!(
        store.install_archive(&bytes, Some(&expected), true),
        Err(AddonError::Verification)
    ));
    assert!(!store.directory.try_exists()?);
    Ok(())
}

#[test]
#[ignore = "requires CRESO_COLOR_PICKER_ZIP from scripts/package-color-picker.sh"]
fn real_color_picker_package_scans_and_preserves_notation() -> Result<(), Box<dyn std::error::Error>>
{
    let zip = std::env::var_os("CRESO_COLOR_PICKER_ZIP").ok_or("missing ZIP path")?;
    let dir = tempdir()?;
    let store = AddonStore {
        directory: dir.path().to_owned(),
        bundled_color: None,
    };
    store.install_trusted_local(std::path::Path::new(&zip))?;
    let inventory = store.inventory()?;
    let Some(AddonRuntime::ColorPicker(provider)) = inventory
        .installed
        .first()
        .and_then(|addon| addon.runtime.as_ref())
    else {
        return Err("standalone provider is missing".into());
    };
    let original = "é #0f0 rgba(1, 2, 3, 0.5)";
    let colors = provider.scan_document(original)?;
    assert_eq!(colors.len(), 2);
    let first = colors.first().ok_or("missing color")?;
    assert_eq!(first.rgba, [0, 255, 0, 255]);
    assert_eq!(original.get(first.range.clone()), Some("#0f0"));
    assert_eq!(
        provider.format("#0f0", [255, 0, 0, 255])?.as_deref(),
        Some("#f00")
    );
    assert_eq!(
        provider
            .format("rgba(1, 2, 3, 0.5)", [255, 0, 0, 128])?
            .as_deref(),
        Some("rgba(255, 0, 0, 0.502)")
    );
    Ok(())
}

#[test]
#[ignore = "downloads the signed Joplin release"]
fn install_published_joplin() -> Result<(), Box<dyn std::error::Error>> {
    let catalog = super::StoreCatalog::fetch()?;
    let release = catalog
        .releases()
        .iter()
        .find(|release| release.manifest.id == super::JOPLIN && release.manifest.compatible())
        .ok_or("missing Joplin release")?;
    let dir = tempdir()?;
    let store = AddonStore {
        directory: dir.path().to_owned(),
        bundled_color: None,
    };
    store.install(&catalog, release)?;
    let inventory = store.inventory()?;
    let provider = inventory
        .installed
        .iter()
        .find_map(|addon| {
            if let Some(AddonRuntime::Extension(runtime)) = &addon.runtime {
                runtime.sidebar()
            } else {
                None
            }
        })
        .ok_or("missing Joplin provider")?;
    assert_eq!(provider.id, super::JOPLIN);
    assert!(provider.credential_help.is_some());
    Ok(())
}

fn manifest() -> String {
    BUNDLED_COLOR_PICKER.replace(
        "macos-aarch64",
        &format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH),
    )
}

pub(super) fn archive(manifest: &str, extra: Option<(&str, &[u8])>) -> Result<Vec<u8>, AddonError> {
    archive_with(manifest, extra, zip::CompressionMethod::Deflated)
}

pub(super) fn archive_with(
    manifest: &str,
    extra: Option<(&str, &[u8])>,
    method: zip::CompressionMethod,
) -> Result<Vec<u8>, AddonError> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(method);
    zip.start_file("extension.toml", options)?;
    zip.write_all(manifest.as_bytes())?;
    if let Some((name, executable)) = extra {
        zip.start_file(name, options)?;
        zip.write_all(executable)?;
    }
    Ok(zip.finish()?.into_inner())
}

#[test]
fn image_tool_is_available_only_when_trusted_and_enabled() -> Result<(), AddonError> {
    let dir = tempdir()?;
    let store = AddonStore {
        directory: dir.path().to_owned(),
        bundled_color: None,
    };
    let manifest = include_str!("../../../../extensions/image-editor/extension.toml").replace(
        "macos-aarch64",
        &format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH),
    );
    let package_bytes = archive(&manifest, Some(("plugin", PROVIDER)))?;
    assert!(matches!(
        store.install_archive(&package_bytes, None, false),
        Err(AddonError::NativeTrustRequired)
    ));
    store.install_archive(&package_bytes, None, true)?;
    let inventory = store.inventory()?;
    assert!(inventory.installed.iter().any(|addon| {
        addon.manifest.id == "creso.image-editor"
            && matches!(addon.runtime, Some(AddonRuntime::ImageTool(_)))
    }));
    store.set_enabled("creso.image-editor", false)?;
    assert!(
        store
            .inventory()?
            .installed
            .iter()
            .all(|addon| addon.runtime.is_none())
    );
    let duplicate = manifest.replace(r#""jpeg""#, r#""png""#);
    assert!(matches!(
        Package::read(&archive(&duplicate, Some(("plugin", PROVIDER)))?),
        Err(AddonError::Invalid("invalid image tool"))
    ));
    Ok(())
}

#[test]
fn image_tool_api_three_adds_annotations_and_keeps_older_packages_compatible()
-> Result<(), AddonError> {
    let platform = format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH);
    let current = include_str!("../../../../extensions/image-editor/extension.toml")
        .replace("macos-aarch64", &platform);
    let manifest = super::package::parse_manifest(&current)?;
    assert!(manifest.compatible());
    assert!(manifest.commands.iter().any(|command| {
        command.id == "annotate"
            && command.image_interaction() == crate::image_api::ImageMode::Annotate
    }));

    for (command, version) in [("resize", 1), ("annotate", 2)] {
        let legacy = current
            .split_once(&format!("\n[[commands]]\nid = \"{command}\""))
            .map_or_else(String::new, |(legacy, _)| {
                legacy.replace("api_version = 3", &format!("api_version = {version}"))
            });
        let package = Package::read(&archive(&legacy, Some(("plugin", PROVIDER)))?)?;
        assert!(package.manifest.compatible());
        assert_eq!(package.manifest.commands.len(), version);
        package.check_compatibility()?;
    }

    let invalid = current.replace("api_version = 3", "api_version = 2");
    assert!(matches!(
        super::package::parse_manifest(&invalid),
        Err(AddonError::Invalid("annotations require image tool API 3"))
    ));
    Ok(())
}

#[test]
fn platforms_are_an_os_and_an_architecture() {
    for platform in ["macos-aarch64", "linux-x86_64", "linux-aarch64"] {
        assert!(super::valid_platform(platform), "{platform}");
    }
    for platform in [
        "",
        "linux",
        "-x86_64",
        "linux-",
        "Linux-x86_64",
        "linux x86_64",
        "linux_gnu-x86_64",
        "linux-x86.64",
    ] {
        assert!(!super::valid_platform(platform), "{platform}");
    }
    let current = format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH);
    assert!(super::valid_platform(&current), "{current}");
}
