use super::*;
use creso_extensions::addons::ThemeSource;
use creso_kit::component::highlighter::SyntaxColors;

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
fn reloading_user_file_replaces_colors_and_keeps_fonts_independent() -> creso_kit::Result<()> {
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
fn user_theme_overrides_builtin_id_and_appears_in_matching() -> creso_kit::Result<()> {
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
        let _: creso_kit::component::ThemeSet = serde_json::from_str(file)?;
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

const THEME_DOC: &str = include_str!("../../../../docs/user/themes.md");

fn dark_catalog() -> ThemeCatalog {
    let base = Scheme {
        config: Rc::default(),
        category: DEFAULT_DARK.category,
        swatches: [Hsla::default(); 4],
        accent: None,
        ansi: DEFAULT_DARK.ansi,
    };
    ThemeCatalog {
        builtin: BTreeMap::from([(DEFAULT_DARK.id.into(), base)]),
        custom: BTreeMap::new(),
        packaged: BTreeMap::new(),
        packaged_key: Vec::new(),
    }
}

/// The JSON block under `## Example` in the user docs on themes.
fn documented_example() -> Option<&'static str> {
    let example = THEME_DOC.split_once("\n## Example\n")?.1;
    let block = example.split_once("```json\n")?.1;
    Some(block.split_once("\n```")?.0)
}

#[test]
fn documented_example_theme_loads_with_its_editor_and_syntax_colors()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let example = documented_example().ok_or("docs/user/themes.md has no JSON example")?;
    fs::write(dir.path().join("pulse-neon.json"), example)?;
    let mut catalog = dark_catalog();
    catalog.replace_custom(read_themes(dir.path())?);

    let scheme = catalog
        .get("pulse-neon")
        .ok_or("example theme was not loaded")?;
    assert_eq!(scheme.config.name.as_ref(), "Pulse Neon");
    assert!(scheme.config.mode.is_dark());
    assert_eq!(scheme.accent, Some(rgb(0x00ff_3ea5).into()));
    assert_ne!(scheme.ansi, DEFAULT_DARK.ansi);
    let highlight = scheme.config.highlight.as_ref().ok_or("no highlight")?;
    assert_eq!(
        highlight.editor_background,
        Some(rgb(0x000b_0912).into()),
        "the example sets the editor background"
    );
    assert!(highlight.syntax.style("keyword").is_some());
    assert!(highlight.syntax.style("string.escape").is_some());
    Ok(())
}

#[test]
fn documented_syntax_token_names_match_the_theme_format() -> Result<(), Box<dyn std::error::Error>>
{
    let line = THEME_DOC
        .lines()
        .find_map(|line| line.strip_prefix("Token names: "))
        .ok_or("docs/user/themes.md lists no token names")?;
    let documented: Vec<&str> = line
        .trim_end_matches('.')
        .split(", ")
        .map(|name| name.trim_matches('`'))
        .collect();
    let syntax: serde_json::Map<String, serde_json::Value> = documented
        .iter()
        .map(|name| {
            (
                (*name).to_owned(),
                serde_json::json!({ "color": "#123456" }),
            )
        })
        .collect();
    let set: CustomThemeSet = serde_json::from_value(serde_json::json!({
        "themes": [{ "name": "Tokens", "mode": "dark", "highlight": { "syntax": syntax } }]
    }))?;
    let highlight = set
        .themes
        .into_iter()
        .next()
        .and_then(|theme| theme.config.highlight)
        .ok_or("no highlight")?;
    // Serializing back names every token field the format has.
    let known = serde_json::to_value(&highlight.syntax)?;
    let mut known: Vec<&str> = known
        .as_object()
        .ok_or("syntax is not an object")?
        .keys()
        .map(String::as_str)
        .collect();
    known.sort_unstable();
    let mut documented = documented;
    documented.sort_unstable();
    assert_eq!(documented, known);
    Ok(())
}

#[test]
fn malformed_highlight_skips_the_whole_file() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    fs::write(
        dir.path().join("broken.json"),
        r##"{"themes":[{"name":"Broken","mode":"dark","colors":{"background":"#000000"},
            "highlight":{"editor.background":"not a color","syntax":{}}}]}"##,
    )?;
    let mut catalog = dark_catalog();
    catalog.replace_custom(read_themes(dir.path())?);
    assert!(catalog.get("broken").is_none());
    Ok(())
}

#[test]
fn theme_without_highlight_uses_the_default_editor_colors() -> Result<(), Box<dyn std::error::Error>>
{
    let one_dark: CustomThemeSet =
        serde_json::from_str(include_str!("../../themes/creso-one-dark.json"))?;
    let config = one_dark
        .themes
        .into_iter()
        .next()
        .map(|theme| theme.config)
        .ok_or("missing fixture theme")?;
    let mut catalog = dark_catalog();
    if let Some(base) = catalog.builtin.get_mut(DEFAULT_DARK.id) {
        base.config = Rc::new(config);
    }
    let set = serde_json::from_str(
        r##"{"themes":[{"name":"Plain","mode":"dark","colors":{"background":"#050505"}}]}"##,
    )?;
    catalog.replace_custom(vec![("plain".into(), set)]);
    let scheme = catalog.get("plain").ok_or("missing theme")?;
    let highlight = scheme.config.highlight.as_ref().ok_or("no highlight")?;
    assert_eq!(highlight.editor_background, Some(rgb(0x0028_2c34).into()));
    Ok(())
}

#[test]
fn highlight_without_syntax_loads() -> Result<(), Box<dyn std::error::Error>> {
    let json = r##"{"themes":[{"name":"No Syntax","mode":"dark",
        "highlight":{"editor.background":"#101010"}}]}"##;
    let set: CustomThemeSet = serde_json::from_str(json)?;
    let mut catalog = dark_catalog();
    catalog.replace_custom(vec![("plain".into(), set)]);
    let highlight = catalog
        .get("plain")
        .and_then(|scheme| scheme.config.highlight.clone())
        .ok_or("user theme without syntax was not loaded")?;
    assert_eq!(highlight.syntax, SyntaxColors::default());
    assert!(highlight.editor_background.is_some());

    let sources = vec![ThemeSource {
        file: "plain.json".into(),
        json: json.into(),
    }];
    assert_eq!(packages::parse_sources("pkg", sources).len(), 1);
    Ok(())
}

#[test]
fn builtin_themes_keep_their_tab_status_bar_and_link_colors()
-> Result<(), Box<dyn std::error::Error>> {
    for file in FILES {
        let set: CustomThemeSet = serde_json::from_str(file)?;
        for scheme in set.themes {
            let config = Rc::new(scheme.config);
            let mut theme = Theme::default();
            theme.apply_config(&config);
            chrome::apply_chrome_fallbacks(&mut theme, &config);
            let name = &config.name;
            assert_eq!(theme.status_bar, theme.sidebar, "{name}: status bar");
            assert_eq!(theme.tab, theme.tab_bar, "{name}: inactive tab");
            assert_eq!(
                theme.tab_foreground, theme.muted_foreground,
                "{name}: tab text"
            );
            assert_eq!(
                theme.tab_active_foreground, theme.foreground,
                "{name}: active tab text"
            );
            assert_eq!(theme.link, theme.primary, "{name}: link");
        }
    }
    Ok(())
}

/// Every built-in theme with its name, as the app applies it.
pub(crate) fn builtin_themes() -> Result<Vec<(String, Theme)>, serde_json::Error> {
    let mut themes = Vec::new();
    for file in FILES {
        let set: CustomThemeSet = serde_json::from_str(file)?;
        for scheme in set.themes {
            let config = Rc::new(scheme.config);
            let mut theme = Theme::default();
            theme.apply_config(&config);
            chrome::apply_chrome_fallbacks(&mut theme, &config);
            themes.push((config.name.to_string(), theme));
        }
    }
    Ok(themes)
}

/// WCAG contrast ratio of two opaque colors.
fn contrast(a: Hsla, b: Hsla) -> f32 {
    let luminance = |color: Hsla| {
        let rgb = color.to_rgb();
        let channel = |c: f32| {
            if c <= 0.040_45 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        0.0722f32.mul_add(
            channel(rgb.b),
            0.2126f32.mul_add(channel(rgb.r), 0.7152 * channel(rgb.g)),
        )
    };
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

#[test]
fn builtin_primary_buttons_stay_readable() -> Result<(), Box<dyn std::error::Error>> {
    for (name, theme) in builtin_themes()? {
        let label = theme.button_primary_foreground;
        // A press is brief, so it only has to meet the minimum for large text.
        for (state, background, minimum) in [
            ("normal", theme.button_primary, 4.0),
            ("hover", theme.button_primary_hover, 4.0),
            ("pressed", theme.button_primary_active, 3.0),
        ] {
            let ratio = contrast(background, label);
            assert!(ratio >= minimum, "{name}: {state} is {ratio:.2}");
        }
    }
    Ok(())
}
