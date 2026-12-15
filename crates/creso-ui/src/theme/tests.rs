use super::*;

#[test]
fn custom_theme_uses_light_defaults_for_missing_or_invalid_colors()
-> Result<(), Box<dyn std::error::Error>> {
    let swatches = DEFAULT_LIGHT.preview_swatches.map(|v| rgb(v).into());
    let base = Scheme {
        config: Rc::default(),
        category: DEFAULT_LIGHT.category,
        swatches,
        accent: None,
        ansi: DEFAULT_LIGHT.ansi,
    };
    let mut catalog = ThemeCatalog {
        builtin: BTreeMap::from([(DEFAULT_LIGHT.id.into(), base)]),
        custom: BTreeMap::new(),
        packaged: BTreeMap::new(),
        packaged_key: Vec::new(),
    };
    let set = serde_json::from_str(
        r##"{"themes":[{"name":"Test","mode":"light","category":"matte","active_tab_accent":"invalid",
                "colors":{"background":"invalid","foreground":"#123456"}}]}"##,
    )?;
    catalog.replace_custom(vec![("custom".into(), set)]);

    let scheme = catalog.get("custom").ok_or("missing custom theme")?;
    let [background, _, primary, secondary] = swatches;
    assert_eq!(scheme.category, ThemeCategory::Matte);
    assert_eq!(
        scheme.swatches,
        [background, rgb(0x0012_3456).into(), primary, secondary]
    );
    assert_eq!(scheme.accent, None);
    assert_eq!(scheme.ansi, DEFAULT_LIGHT.ansi);
    let matte_matches: Vec<&str> = catalog
        .matching("matte")
        .into_iter()
        .map(|(id, _)| id.as_str())
        .collect();
    assert_eq!(matte_matches, vec!["custom"]);
    Ok(())
}

#[test]
fn reloading_user_file_replaces_colors_and_keeps_fonts_independent() -> gpui_kit::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("ocean.json");
    let mut source: serde_json::Value =
        serde_json::from_str(include_str!("../../themes/creso-daylight.json"))?;
    let theme = source
        .get_mut("themes")
        .and_then(|list| list.get_mut(0))
        .and_then(serde_json::Value::as_object_mut)
        .ok_or_else(|| io::Error::other("missing fixture theme"))?;
    theme.insert("mono_font.family".into(), "Missing Font".into());
    fs::write(&path, serde_json::to_vec(&source)?)?;
    let base = Scheme {
        config: Rc::default(),
        category: DEFAULT_LIGHT.category,
        swatches: [Hsla::default(); 4],
        accent: None,
        ansi: DEFAULT_LIGHT.ansi,
    };
    let mut catalog = ThemeCatalog {
        builtin: BTreeMap::from([(DEFAULT_LIGHT.id.into(), base)]),
        custom: BTreeMap::new(),
        packaged: BTreeMap::new(),
        packaged_key: Vec::new(),
    };
    catalog.replace_custom(read_themes(dir.path())?);
    let entry = catalog
        .get("ocean")
        .ok_or_else(|| io::Error::other("user theme was not loaded"))?;
    assert!(entry.config.mono_font_family.is_none());
    assert_eq!(entry.ansi, DEFAULT_LIGHT.ansi);
    assert_eq!(entry.accent, Some(rgb(0x4f_46e5).into()));
    fs::write(
        &path,
        r##"{"themes":[{"name":"Revised","mode":"light","active_tab_accent":"#123456"}]}"##,
    )?;
    catalog.replace_custom(read_themes(dir.path())?);
    assert!(catalog.get("ocean").is_some_and(
            |s| s.config.name == "Revised" && s.accent == Some(rgb(0x12_34_56).into())
        ));
    fs::remove_file(path)?;
    catalog.replace_custom(read_themes(dir.path())?);
    assert!(catalog.get("ocean").is_none());
    assert!(catalog.get(DEFAULT_LIGHT.id).is_some());
    Ok(())
}

#[test]
fn user_theme_overrides_builtin_id_and_appears_in_matching() -> gpui_kit::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join(format!("{}.json", DEFAULT_DARK.id));
    let mut source: serde_json::Value =
        serde_json::from_str(include_str!("../../themes/creso-one-dark.json"))?;
    let theme = source
        .get_mut("themes")
        .and_then(|list| list.get_mut(0))
        .and_then(serde_json::Value::as_object_mut)
        .ok_or_else(|| io::Error::other("missing fixture theme"))?;
    theme.insert("name".into(), "Creso One Dark User Copy".into());
    fs::write(&path, serde_json::to_vec(&source)?)?;

    let base = Scheme {
        config: Rc::default(),
        category: DEFAULT_DARK.category,
        swatches: [Hsla::default(); 4],
        accent: None,
        ansi: DEFAULT_DARK.ansi,
    };
    let mut catalog = ThemeCatalog {
        builtin: BTreeMap::from([(DEFAULT_DARK.id.into(), base)]),
        custom: BTreeMap::new(),
        packaged: BTreeMap::new(),
        packaged_key: Vec::new(),
    };
    catalog.replace_custom(read_themes(dir.path())?);

    assert!(catalog.origin(DEFAULT_DARK.id).is_some());
    assert_eq!(
        catalog.get(DEFAULT_DARK.id).map(|s| s.config.name.as_ref()),
        Some("Creso One Dark User Copy")
    );
    let names: Vec<_> = catalog
        .matching("")
        .into_iter()
        .map(|(_, s)| s.config.name.to_string())
        .collect();
    assert!(names.contains(&"Creso One Dark User Copy".into()));
    assert_eq!(
        names
            .iter()
            .filter(|n| n.as_str() == "Creso One Dark User Copy")
            .count(),
        1
    );
    Ok(())
}

#[test]
fn every_builtin_is_a_color_only_scheme() -> Result<(), serde_json::Error> {
    let mut entries = Vec::new();
    for file in FILES {
        let _: gpui_kit::component::ThemeSet = serde_json::from_str(file)?;
        let set: CustomThemeSet = serde_json::from_str(file)?;
        for definition in set.themes {
            let theme = definition.config;
            assert!(theme.mono_font_family.is_none() && theme.font_family.is_none());
            assert!(theme.highlight.is_some());
            let category = definition
                .category
                .unwrap_or_else(|| ThemeCategory::from_is_dark(theme.mode.is_dark()));
            entries.push((theme.name.to_string(), theme.mode.is_dark(), category));
        }
    }
    for meta in BUILTIN_THEMES {
        assert!(entries.contains(&(
            meta.name.into(),
            meta.appearance == creso_core::theme::ThemeAppearance::Dark,
            meta.category,
        )));
    }
    assert_eq!(entries.len(), BUILTIN_THEMES.len());
    Ok(())
}
