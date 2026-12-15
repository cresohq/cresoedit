use std::error::Error;
use std::io::{Cursor, Write as _};

use tempfile::tempdir;
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

use super::{AddonError, AddonKind, AddonStore};

const MANIFEST: &str = r#"id = "acme.night-themes"
name = "Night Themes"
description = "Two dark themes."
version = "1.0.0"
api_version = 1
kind = "theme"

[[themes]]
file = "themes/night.json"
"#;

const THEME: &str = r##"{
  "name": "Night",
  "themes": [{
    "name": "Night",
    "mode": "dark",
    "colors": { "background": "#101018", "foreground": "#e0e0f0", "selection.background": "#4466aa66" },
    "terminal_ansi": ["#000000", "#111111", "#222222", "#333333", "#444444", "#555555", "#666666", "#777777",
                      "#888888", "#999999", "#aaaaaa", "#bbbbbb", "#cccccc", "#dddddd", "#eeeeee", "#ffffff"]
  }]
}"##;

fn archive(manifest: &str, files: &[(&str, &str)]) -> Result<Vec<u8>, Box<dyn Error>> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    zip.start_file("extension.toml", SimpleFileOptions::default())?;
    zip.write_all(manifest.as_bytes())?;
    for (name, text) in files {
        zip.start_file(*name, SimpleFileOptions::default())?;
        zip.write_all(text.as_bytes())?;
    }
    Ok(zip.finish()?.into_inner())
}

fn store(dir: &std::path::Path) -> AddonStore {
    AddonStore {
        directory: dir.join("addons"),
        bundled_color: None,
    }
}

fn install(files: &[(&str, &str)], manifest: &str) -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    store(dir.path()).install_local(&write(dir.path(), &archive(manifest, files)?)?)?;
    Ok(())
}

fn write(dir: &std::path::Path, bytes: &[u8]) -> Result<std::path::PathBuf, Box<dyn Error>> {
    let path = dir.join("package.zip");
    std::fs::write(&path, bytes)?;
    Ok(path)
}

fn rejected(files: &[(&str, &str)], manifest: &str) -> String {
    match install(files, manifest) {
        Ok(()) => String::new(),
        Err(error) => error.to_string(),
    }
}

#[test]
fn theme_package_installs_without_a_native_trust_prompt() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let store = store(dir.path());
    let path = write(
        dir.path(),
        &archive(MANIFEST, &[("themes/night.json", THEME)])?,
    )?;
    store.install_local(&path)?;
    let inventory = store.inventory()?;
    let [addon] = inventory.installed.as_slice() else {
        return Err("expected one installed package".into());
    };
    assert_eq!(addon.manifest.kind, AddonKind::Theme);
    assert!(addon.enabled && addon.runtime.is_none());
    let sources = store.theme_sources("acme.night-themes")?;
    assert_eq!(sources.len(), 1);
    assert_eq!(
        sources.first().map(|s| s.file.as_str()),
        Some("themes/night.json")
    );
    Ok(())
}

#[test]
fn disabled_and_removed_theme_packages_stay_out_of_the_enabled_list() -> Result<(), Box<dyn Error>>
{
    let dir = tempdir()?;
    let store = store(dir.path());
    let path = write(
        dir.path(),
        &archive(MANIFEST, &[("themes/night.json", THEME)])?,
    )?;
    store.install_local(&path)?;
    store.set_enabled("acme.night-themes", false)?;
    assert!(store.inventory()?.installed.iter().all(|a| !a.enabled));
    store.remove("acme.night-themes")?;
    assert!(store.inventory()?.installed.is_empty());
    assert!(store.theme_sources("acme.night-themes").is_err());
    Ok(())
}

#[test]
fn invalid_themes_are_rejected_with_a_clear_error() {
    let file = |text: &str| rejected(&[("themes/night.json", text)], MANIFEST);
    assert!(file("not json").contains("themes `themes/night.json`"));
    assert!(file(r#"{"themes": []}"#).contains("1 to 16 themes"));
    assert!(
        file(r##"{"themes":[{"name":"X","mode":"dark","colors":{"foreground":"#fff"}}]}"##)
            .contains("no `background` color")
    );
    assert!(file(r#"{"themes":[{"name":"X","mode":"blue","colors":{}}]}"#).contains("blue"),);
    assert!(
        file(
            r##"{"themes":[{"name":"X","mode":"dark","colors":{"background":"red","foreground":"#fff"}}]}"##
        )
        .contains("color `background`")
    );
    assert!(
        file(
            r##"{"themes":[{"name":"X","mode":"dark","colors":{"background":"#000","foreground":"#fff"},"terminal_ansi":["#000"]}]}"##
        )
        .contains("themes `themes/night.json`")
    );
}

#[test]
fn package_structure_is_checked() {
    // The listed file is missing.
    assert!(rejected(&[], MANIFEST).contains("listed theme files"));
    // A file the manifest does not name.
    assert!(
        rejected(
            &[("themes/night.json", THEME), ("extra.json", THEME)],
            MANIFEST
        )
        .contains("listed theme files")
    );
    // No `[[themes]]` at all.
    let none = MANIFEST.replace("[[themes]]\nfile = \"themes/night.json\"\n", "");
    assert!(rejected(&[], &none).contains("list 1 to 16 theme files"));
    // Paths that leave the package.
    for path in [
        "../night.json",
        "/etc/night.json",
        "themes//night.json",
        "night.txt",
    ] {
        let manifest = MANIFEST.replace("themes/night.json", path);
        assert!(
            rejected(&[], &manifest).contains("themes[0].file"),
            "{path}"
        );
    }
    // The same file twice.
    let twice = format!("{MANIFEST}\n[[themes]]\nfile = \"themes/night.json\"\n");
    assert!(rejected(&[("themes/night.json", THEME)], &twice).contains("listed twice"));
}

#[test]
fn other_kinds_cannot_carry_themes() {
    let manifest = MANIFEST.replace(
        "kind = \"theme\"",
        "kind = \"extension\"\nplatform = \"macos-aarch64\"",
    );
    assert!(
        super::package::parse_manifest(&manifest)
            .is_err_and(|error| matches!(error, AddonError::Invalid("themes require kind theme")))
    );
}

#[test]
fn theme_packages_must_not_ask_for_commands_or_a_platform() {
    let manifest = format!("{MANIFEST}\n[[commands]]\nid = \"x\"\nlabel = \"X\"\n");
    assert!(super::package::parse_manifest(&manifest).is_err());
    let manifest = MANIFEST.replace(
        "kind = \"theme\"",
        "kind = \"theme\"\nplatform = \"macos-aarch64\"",
    );
    assert!(super::package::parse_manifest(&manifest).is_err());
}
