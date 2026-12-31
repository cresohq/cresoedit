use super::*;

#[test]
fn loads_custom_pack_and_resolves_images_relative_to_manifest() -> creso_kit::Result<()> {
    let parent = tempfile::tempdir()?;
    let root = parent.path().join("local");
    fs::create_dir(&root)?;
    fs::write(
        root.join("icon.svg"),
        r#"<svg xmlns="http://www.w3.org/2000/svg"/>"#,
    )?;
    fs::write(
        root.join("manifest.json"),
        r#"{"name":"Local","id":"local","default_file":"icon.svg","default_folder":"icon.svg","default_folder_open":"icon.svg"}"#,
    )?;
    let registry = IconPackRegistry::load_user_packs(
        parent.path(),
        r#"{"name":"Built-in","id":"vscode-icons-mac","default_file":"file.svg","default_folder":"folder.svg","default_folder_open":"folder-open.svg"}"#,
    )?;
    let icon = registry.resolve("local", IconName::File, |p| {
        p.resolve_file("file", "", false)
    });
    assert!(
        matches!(icon, ResolvedIcon::FilePath(path) if path == root.canonicalize()?.join("icon.svg"))
    );
    Ok(())
}

#[test]
fn icon_pack_overrides_language_pack_icon_and_minimal_stays_lucide() {
    let dark = b"<svg id=\"dark\"/>".to_vec();
    let light = b"<svg id=\"light\"/>".to_vec();
    let mut language_icons = LanguageIcons::default();
    assert!(language_icons.set(
        "blood",
        &AddonIcons {
            default: Some(dark.clone()),
            light: Some(light.clone()),
        }
    ));
    assert!(language_icons.set(
        "rust",
        &AddonIcons {
            default: Some(dark.clone()),
            light: None,
        }
    ));
    let registry = IconPackRegistry::builtin(
        r#"{"name":"Built-in","id":"vscode-icons-mac","default_file":"file.svg","default_folder":"folder.svg","default_folder_open":"folder-open.svg","file_extensions":{"rs":"rust.svg"}}"#,
    )
    .with_language_icons(Arc::new(language_icons));

    // Icon pack match wins over the language pack icon.
    let rust = registry.resolve_file(DEFAULT_ID, "main.rs", LanguageId::Rust, false);
    assert!(
        matches!(rust, ResolvedIcon::Embedded(path) if path.as_ref() == "icon-packs/vscode-icons-mac/rust.svg")
    );
    // Unknown extension in the icon pack falls back to the language pack icon (dark & light).
    let blood_dark = registry.resolve_file(DEFAULT_ID, "main.blood", LanguageId::Blood, false);
    assert!(matches!(blood_dark, ResolvedIcon::Image(img) if img.bytes() == dark.as_slice()));
    let blood_light = registry.resolve_file(DEFAULT_ID, "main.blood", LanguageId::Blood, true);
    assert!(matches!(blood_light, ResolvedIcon::Image(img) if img.bytes() == light.as_slice()));
    // Minimal mode always stays Lucide.
    let minimal = registry.resolve_file("minimal", "main.blood", LanguageId::Blood, false);
    assert!(matches!(
        minimal,
        ResolvedIcon::MinimalLucide(IconName::File)
    ));
    // Missing language icon falls back to the icon pack's default file icon.
    let plain = registry.resolve_file(DEFAULT_ID, "notes.txt", LanguageId::PlainText, false);
    assert!(
        matches!(plain, ResolvedIcon::Embedded(path) if path.as_ref() == "icon-packs/vscode-icons-mac/file.svg")
    );
}
