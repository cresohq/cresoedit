use std::io::{Cursor, Write as _};
use std::path::{Path, PathBuf};

use tempfile::tempdir;
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

use super::package::{Package, parse_manifest};
use super::{
    AddonError, AddonKind, AddonRuntime, AddonStore, BUNDLED_COLOR_PICKER, COLOR_PICKER,
    InstalledAddon, bundled_addons_dir,
};

/// Recreate the first native release for migrations from same-version prototypes.
pub(super) fn first_release(manifest: &str) -> Result<String, AddonError> {
    let mut fields: toml::Table =
        toml::from_str(manifest).map_err(|_| AddonError::Invalid("invalid native manifest"))?;
    fields.insert("version".into(), toml::Value::String("1.0.0".into()));
    toml::to_string(&fields).map_err(|_| AddonError::Invalid("cannot encode native manifest"))
}

const PROVIDER: &[u8] = b"#!/bin/sh\nexit 0\n";
/// Color Picker 1.1.0, a color provider with a protocol of its own.
const RETIRED: &str = r#"id = "creso.color-picker"
name = "Color Picker"
description = "Preview and edit color literals in the editor."
version = "1.1.0"
api_version = 2
kind = "color-picker"
platform = "macos-aarch64"

[[commands]]
id = "edit-color-at-cursor"
label = "Edit Color Under Cursor"
"#;

/// Whether `runtime` is the Color Picker 2 extension with its color tool.
fn is_color_extension(runtime: Option<&AddonRuntime>) -> bool {
    matches!(runtime, Some(AddonRuntime::Extension(extension))
        if extension.language_tools().iter().any(|tool| tool.colors))
}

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
            .any(|addon| is_color_extension(addon.runtime.as_ref()))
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
    #[cfg(windows)]
    let provider = windows_plugin(None)?;
    #[cfg(not(windows))]
    let provider = PROVIDER.to_vec();
    let bundled = dir.path().join("color-picker.zip");
    std::fs::write(&bundled, archive(&manifest(), Some(("plugin", &provider)))?)?;
    let store = AddonStore {
        directory: dir.path().join("addons"),
        bundled_color: Some(bundled),
    };
    let inventory = store.inventory()?;
    let extension = inventory
        .installed
        .iter()
        .find_map(|addon| match &addon.runtime {
            Some(AddonRuntime::Extension(extension)) => Some(extension),
            _ => None,
        })
        .ok_or("missing Color Picker")?;
    let binary = extension.binary();
    let path = binary.path()?;
    let cache = dirs::cache_dir().ok_or("no cache directory")?;
    assert!(path.starts_with(cache.join("cresoedit").join("extension-bin")));
    let temp = std::env::temp_dir();
    if !cache.starts_with(&temp) {
        assert!(!path.starts_with(&temp));
    }
    // A cleaner deletes the file; the next start extracts it again from the installed archive.
    std::fs::remove_file(&path)?;
    let mut command = binary.command()?;
    command.stdout(std::process::Stdio::null());
    assert!(binary.spawn(&mut command)?.wait()?.success());
    assert!(path.is_file());
    Ok(())
}

#[test]
fn unsupported_api_update_preserves_disabled_state() -> Result<(), AddonError> {
    let dir = tempdir()?;
    let store = AddonStore {
        directory: dir.path().to_owned(),
        bundled_color: None,
    };
    let old = manifest()
        .replace("api_version = 1", "api_version = 999")
        .replace("2.0.1", "1.0.0");
    std::fs::write(
        store.marker(COLOR_PICKER, "zip"),
        archive(&old, Some(("plugin", PROVIDER)))?,
    )?;
    store.set_enabled(COLOR_PICKER, false)?;
    let inventory = store.inventory()?;
    assert!(inventory.installed.is_empty() && inventory.errors.is_empty());
    assert!(matches!(inventory.incompatible.as_slice(), [item] if item.api_version==999));
    store.install_archive(
        &archive(&manifest(), Some(("plugin", PROVIDER)))?,
        None,
        true,
    )?;
    let inventory = store.inventory()?;
    assert_eq!(inventory.incompatible, Vec::new());
    assert!(matches!(inventory.installed.as_slice(), [item] if !item.enabled));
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
        &manifest().replace("api_version = 1", "api_version = 9"),
        Some(("plugin", PROVIDER)),
    )?;
    assert!(matches!(
        store.install_archive(&incompatible, None, true),
        Err(AddonError::NeedsNewerEditor(9))
    ));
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
    assert_eq!(parsed.manifest.kind, AddonKind::Extension);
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
fn color_picker_one_is_retired_and_gives_way_to_the_bundled_copy() -> Result<(), AddonError> {
    let retired = RETIRED.replace("macos-aarch64", &super::host_platform());
    let parsed = super::package::parse_manifest(&retired)?;
    assert_eq!(
        parsed.incompatibility(),
        Some(super::Incompatibility::Retired)
    );
    let package = Package::read(&archive(&retired, Some(("plugin", PROVIDER)))?)?;
    assert!(matches!(package.activate(None), Err(AddonError::Retired)));
    // Only the Color Picker may use the old kind.
    let other = retired.replace(COLOR_PICKER, "example.colors");
    assert!(super::package::parse_manifest(&other).is_err());

    let dir = tempdir()?;
    let bundled = dir.path().join("bundled.zip");
    std::fs::write(&bundled, archive(&manifest(), Some(("plugin", PROVIDER)))?)?;
    let addons = dir.path().join("addons");
    std::fs::create_dir_all(&addons)?;
    let installed = addons.join(format!("{COLOR_PICKER}.zip"));
    std::fs::write(&installed, archive(&retired, Some(("plugin", PROVIDER)))?)?;
    let store = AddonStore {
        directory: addons,
        bundled_color: Some(bundled),
    };
    let inventory = store.inventory()?;
    assert_eq!(inventory.errors, Vec::<String>::new());
    let [addon] = inventory.installed.as_slice() else {
        return Err(AddonError::Invalid("expected the bundled Color Picker"));
    };
    assert_eq!(addon.manifest.version.to_string(), "2.0.1");
    assert!(is_color_extension(addon.runtime.as_ref()));
    assert!(installed.exists(), "nothing is deleted");

    // Without a bundled copy the retired one is reported.
    let store = AddonStore {
        bundled_color: None,
        ..store
    };
    let inventory = store.inventory()?;
    assert!(inventory.installed.is_empty());
    assert!(
        inventory
            .incompatible
            .iter()
            .any(|manifest| manifest.id == COLOR_PICKER && !manifest.compatible())
    );
    Ok(())
}

#[test]
#[ignore = "requires CRESO_COLOR_PICKER_ZIP from scripts/package-color-picker.sh"]
fn real_color_picker_package_reports_and_formats_colors() -> Result<(), Box<dyn std::error::Error>>
{
    use crate::language_tools::{DocumentInfo, LanguageTools};

    let zip = std::env::var_os("CRESO_COLOR_PICKER_ZIP").ok_or("missing ZIP path")?;
    let dir = tempdir()?;
    let store = AddonStore {
        directory: dir.path().to_owned(),
        bundled_color: None,
    };
    store.install_trusted_local(std::path::Path::new(&zip))?;
    let inventory = store.inventory()?;
    let Some(AddonRuntime::Extension(extension)) = inventory
        .installed
        .first()
        .and_then(|addon| addon.runtime.as_ref())
    else {
        return Err("the Color Picker extension is missing".into());
    };
    let tools = LanguageTools::new(
        1,
        COLOR_PICKER,
        extension.session_program(),
        extension.language_tools(),
        std::sync::Arc::default(),
    )?;
    let found = tools
        .color_tool_for("theme.css", "css")
        .ok_or("no color tool for CSS")?;
    let original = "é #0f0 rgba(1, 2, 3, 0.5)";
    let info = DocumentInfo {
        path: "/theme.css".into(),
        language: "css".into(),
        project: None,
    };
    let report = tools.open(7, &found.tool, &info, 1, &original.into(), None)?;
    let colors = report.colors.ok_or("expected colors")?;
    assert_eq!(colors.len(), 2);
    let first = colors.first().ok_or("missing color")?;
    assert_eq!(first.rgba, [0, 255, 0, 255]);
    assert_eq!(original.get(first.range.clone()), Some("#0f0"));
    let format = |literal: &str, rgba| {
        tools.format_color(
            7,
            1,
            &creso_extension_api::language::FormatColorParams {
                tool: found.tool.clone(),
                literal: literal.into(),
                rgba,
            },
        )
    };
    assert_eq!(format("#0f0", [255, 0, 0, 255])?.as_deref(), Some("#f00"));
    assert_eq!(
        format("rgba(1, 2, 3, 0.5)", [255, 0, 0, 128])?.as_deref(),
        Some("rgba(255, 0, 0, 0.502)")
    );
    tools.stop();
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

/// A real Windows executable for tests that exercise the native plugin protocol.
/// The capture path is compiled into the fixture, never passed through a shell.
#[cfg(windows)]
pub(super) fn windows_plugin(log: Option<(&std::path::Path, bool)>) -> std::io::Result<Vec<u8>> {
    let dir = tempdir()?;
    let src = dir.path().join("fixture.rs");
    let exe = dir.path().join("fixture.exe");
    std::fs::write(
        &src,
        r##"
use std::io::{self, Write};
fn main() -> io::Result<()> {
    if let Some(path) = option_env!("CAPTURE") {
        let append = option_env!("APPEND").is_some();
        let mut file = std::fs::OpenOptions::new().create(true).write(true)
            .append(append).truncate(!append).open(path)?;
        io::copy(&mut io::stdin(), &mut file)?;
        writeln!(file)?;
        io::stdout().write_all(br#"{"api_version":1,"payload":{"type":"none"}}"#)?;
    }
    Ok(())
}
"##,
    )?;
    let mut compiler = std::process::Command::new("rustc");
    compiler.env_remove("CAPTURE").env_remove("APPEND");
    if let Some((path, append)) = log {
        compiler.env("CAPTURE", path);
        if append {
            compiler.env("APPEND", "1");
        }
    }
    let status = compiler.arg(&src).arg("-o").arg(&exe).status()?;
    if !status.success() {
        return Err(std::io::Error::other(
            "could not compile Windows plugin fixture",
        ));
    }
    std::fs::read(exe)
}

#[test]
fn bundled_add_ons_are_found_next_to_the_installed_app() {
    if cfg!(windows) {
        let expected = Some(PathBuf::from(
            r"C:\Users\Jörg Müller\Apps\CresoEdit 3\addons",
        ));
        for exe in [
            r"C:\Users\Jörg Müller\Apps\CresoEdit 3\cresoedit.exe",
            // The console copy, started from a terminal with `bin` on PATH.
            r"C:\Users\Jörg Müller\Apps\CresoEdit 3\bin\cresoedit.exe",
            r"C:\Users\Jörg Müller\Apps\CresoEdit 3\BIN\cresoedit.exe",
        ] {
            assert_eq!(bundled_addons_dir(Path::new(exe)), expected, "{exe}");
        }
    } else {
        let exe = Path::new("/Applications/CresoEdit.app/Contents/MacOS/cresoedit");
        assert_eq!(
            bundled_addons_dir(exe),
            Some(PathBuf::from(
                "/Applications/CresoEdit.app/Contents/Resources/addons"
            ))
        );
    }
}

#[test]
fn the_windows_package_puts_the_color_picker_where_the_app_looks() {
    let script = include_str!("../../../../scripts/package-windows.sh");
    assert!(script.contains(&format!("COLOR_PICKER_ID=\"{COLOR_PICKER}\"")));
    assert!(script.contains(r#""${APP_DIR}/addons/${COLOR_PICKER_ID}.zip""#));
    // The app itself sits next to the add-ons folder, where `bundled_addons_dir` looks.
    assert!(script.contains(r#""${CONSOLE_BINARY}" "${APP_DIR}/${BIN_NAME}.exe""#));
}

#[test]
fn a_package_can_name_the_oldest_editor_it_works_with() -> Result<(), AddonError> {
    let with = |version: &str| {
        manifest().replace(
            "api_version = 1",
            &format!("api_version = 1\nmin_editor = \"{version}\""),
        )
    };
    assert!(parse_manifest(&with("1.0.0"))?.incompatibility().is_none());
    let error = parse_manifest(&with("999.0.0"))?
        .check_compatibility()
        .err()
        .map(|error| error.to_string());
    assert!(
        error
            .as_deref()
            .is_some_and(|error| error.contains("999.0.0")),
        "{error:?}"
    );
    assert!(parse_manifest(&with("soon")).is_err());
    Ok(())
}

#[test]
fn a_session_continues_only_for_the_same_enabled_build() -> Result<(), AddonError> {
    let dir = tempdir()?;
    let store = AddonStore {
        directory: dir.path().to_owned(),
        bundled_color: None,
    };
    let only = || -> Result<InstalledAddon, AddonError> {
        let mut inventory = store.inventory()?;
        inventory
            .installed
            .pop()
            .ok_or(AddonError::Invalid("missing add-on"))
    };
    let install = |manifest: &str, plugin: &[u8]| {
        store.install_archive(&archive(manifest, Some(("plugin", plugin)))?, None, true)
    };
    install(&manifest(), PROVIDER)?;
    let first = only()?;
    assert!(first.continues_as(&only()?));
    // The same version with another executable.
    install(&manifest(), b"#!/bin/sh\nexit 0\n")?;
    let rebuilt = only()?;
    assert!(!first.continues_as(&rebuilt));
    store.set_enabled(COLOR_PICKER, false)?;
    let disabled = only()?;
    assert!(!rebuilt.continues_as(&disabled) && !disabled.continues_as(&rebuilt));
    Ok(())
}
