use super::*;
use crate::theme::{Scheme, ThemeCategory};
use creso_core::theme::{DARK_DEFAULT, DEFAULT_DARK, DEFAULT_LIGHT};
use creso_kit::rgb;
use std::{collections::BTreeMap, rc::Rc};

fn catalog() -> ThemeCatalog {
    let scheme = |meta: creso_core::theme::BuiltinThemeMeta| Scheme {
        config: Rc::default(),
        category: meta.category,
        swatches: meta.preview_swatches.map(|v| rgb(v).into()),
        accent: None,
        ansi: meta.ansi,
    };
    ThemeCatalog {
        builtin: BTreeMap::from([
            (DEFAULT_DARK.id.into(), scheme(DEFAULT_DARK)),
            (DARK_DEFAULT.into(), scheme(DEFAULT_DARK)),
            (DEFAULT_LIGHT.id.into(), scheme(DEFAULT_LIGHT)),
        ]),
        custom: BTreeMap::new(),
        packaged: BTreeMap::new(),
        packaged_key: Vec::new(),
    }
}

fn source(file: &str, json: &str) -> ThemeSource {
    ThemeSource {
        file: file.into(),
        json: json.into(),
    }
}

const NIGHT: &str = r##"{"themes":[{"name":"Night","mode":"dark","category":"matte",
    "colors":{"background":"#101018","foreground":"#e0e0f0"}}]}"##;
const PAIR: &str = r##"{"themes":[
    {"name":"Day","mode":"light","colors":{"background":"#ffffff","foreground":"#000000"}},
    {"name":"Dusk","mode":"dark","colors":{"background":"#202020","foreground":"#eeeeee"}}]}"##;

#[test]
fn package_themes_are_listed_and_selectable_next_to_built_ins() {
    let mut catalog = catalog();
    let sets = parse_sources(
        "acme.themes",
        vec![
            source("themes/night.json", NIGHT),
            source("themes/pair.json", PAIR),
        ],
    );
    catalog.replace_packaged(vec![("acme.themes".into(), "1.0.0".into())], sets);

    let id = "acme.themes:themes/night";
    assert_eq!(catalog.origin(id), Some("Extension"));
    assert_eq!(catalog.origin(DEFAULT_DARK.id), None);
    let scheme = catalog.get(id);
    assert_eq!(scheme.map(|s| s.category), Some(ThemeCategory::Matte));
    // A file with several themes gets one id per theme.
    assert!(catalog.get("acme.themes:themes/pair/Day").is_some());
    assert!(catalog.get("acme.themes:themes/pair/Dusk").is_some());
    let listed: Vec<&str> = catalog
        .matching("")
        .into_iter()
        .map(|(id, _)| id.as_str())
        .collect();
    assert!(listed.contains(&id) && listed.contains(&DEFAULT_DARK.id));
    assert_eq!(catalog.matching("matte").len(), 1);
}

#[test]
fn removing_the_package_falls_back_to_the_default_theme() {
    let mut catalog = catalog();
    let id = "acme.themes:themes/night";
    catalog.replace_packaged(
        vec![("acme.themes".into(), "1.0.0".into())],
        parse_sources("acme.themes", vec![source("themes/night.json", NIGHT)]),
    );
    assert!(catalog.get(id).is_some());

    catalog.replace_packaged(Vec::new(), Vec::new());
    assert!(catalog.get(id).is_none());
    assert!(catalog.origin(id).is_none());
    assert!(catalog.scheme_config(id).is_none() || catalog.get(DARK_DEFAULT).is_some());
    // The saved id resolves to the default theme instead of failing.
    let fallback = catalog.scheme_config(id);
    let default = catalog.scheme_config(DARK_DEFAULT);
    assert!(fallback.is_some_and(|f| default.is_some_and(|d| Rc::ptr_eq(&f, &d))));
}

#[test]
fn a_broken_theme_file_is_skipped_without_hiding_the_others() {
    let sets = parse_sources(
        "acme.themes",
        vec![
            source("themes/broken.json", "{ nope"),
            source("themes/incomplete.json", r#"{"themes":[{"mode":"dark"}]}"#),
            source("themes/night.json", NIGHT),
        ],
    );
    // The unreadable file is dropped here, the nameless theme when the catalog is built.
    assert_eq!(sets.len(), 2);
    let mut catalog = catalog();
    catalog.replace_packaged(Vec::new(), sets);
    let ids: Vec<&str> = catalog.packaged.keys().map(String::as_str).collect();
    assert_eq!(ids, ["acme.themes:themes/night"]);
}

#[test]
fn user_themes_override_package_themes_with_the_same_id() -> Result<(), serde_json::Error> {
    let mut catalog = catalog();
    let id = "acme.themes:themes/night";
    catalog.replace_packaged(
        Vec::new(),
        parse_sources("acme.themes", vec![source("themes/night.json", NIGHT)]),
    );
    catalog.replace_custom(vec![(id.into(), CustomThemeSet::from_json(NIGHT)?)]);
    assert_eq!(catalog.origin(id), Some("User"));
    assert_eq!(
        catalog
            .matching("")
            .iter()
            .filter(|(i, _)| i.as_str() == id)
            .count(),
        1
    );
    Ok(())
}
