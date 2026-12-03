//! Color schemes registered with GPUI and the independent editor font preference.
use crate::app_state;
use creso_core::{
    AppConfig, resolve_mono_font,
    theme::{
        BUILTIN_THEMES, DARK_DEFAULT, DEFAULT_DARK, DEFAULT_LIGHT, Rgb24, TerminalAnsiPalette,
        ThemeCategory,
    },
};
use gpui_kit::component::{Theme, ThemeConfig, ThemeRegistry, try_parse_color};
use gpui_kit::{App, Hsla, Task, Window, px, rgb};
use notify::{EventKind, RecursiveMode, Watcher};
use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
    rc::Rc,
    sync::OnceLock,
};
use tracing::warn;

const FILES: &[&str] = &[
    include_str!("../themes/creso-one-dark.json"),
    include_str!("../themes/creso-daylight.json"),
    include_str!("../themes/creso-obsidian.json"),
    include_str!("../themes/creso-neon-noir.json"),
    include_str!("../themes/creso-espresso.json"),
    include_str!("../themes/creso-forest.json"),
    include_str!("../themes/creso-arctic.json"),
    include_str!("../themes/creso-sakura-night.json"),
    include_str!("../themes/creso-graphite.json"),
    include_str!("../themes/creso-abyssal.json"),
    include_str!("../themes/creso-carbon-hc.json"),
    include_str!("../themes/creso-paper.json"),
    include_str!("../themes/creso-matcha-light.json"),
    include_str!("../themes/creso-linen.json"),
    include_str!("../themes/creso-mist.json"),
    include_str!("../themes/creso-sage.json"),
    include_str!("../themes/creso-dusk-rose.json"),
    include_str!("../themes/creso-e-ink.json"),
    include_str!("../themes/creso-sand.json"),
];

pub(crate) fn installed_fonts(cx: &App) -> &'static [String] {
    static FONTS: OnceLock<Vec<String>> = OnceLock::new();
    FONTS.get_or_init(|| cx.text_system().all_font_names())
}

pub(crate) fn pack_directory(folder: &str) -> PathBuf {
    AppConfig::default_config_path().with_file_name(folder)
}

pub(crate) struct Scheme {
    pub(crate) config: Rc<ThemeConfig>,
    pub(crate) category: ThemeCategory,
    pub(crate) swatches: [Hsla; 4],
    pub(crate) accent: Option<Hsla>,
    pub(crate) ansi: TerminalAnsiPalette,
}

impl Scheme {
    fn matches_query(&self, query: &str) -> bool {
        self.config.name.to_lowercase().contains(query)
            || self.category.label().to_lowercase().contains(query)
    }
}

pub(crate) struct ThemeCatalog {
    builtin: BTreeMap<String, Scheme>,
    custom: BTreeMap<String, Scheme>,
}

impl ThemeCatalog {
    pub(crate) fn new(cx: &mut App) -> Self {
        let registry = ThemeRegistry::global_mut(cx);
        for file in FILES {
            if let Err(err) = registry.load_themes_from_str(file) {
                warn!(?err, "Invalid built-in theme");
            }
        }
        let builtin = BUILTIN_THEMES
            .iter()
            .filter_map(|meta| {
                let config = registry.themes().get(meta.name)?.clone();
                Some((
                    meta.id.into(),
                    Scheme {
                        config,
                        category: meta.category,
                        swatches: meta.preview_swatches.map(|v| rgb(v).into()),
                        accent: meta.active_tab_accent.map(|v| rgb(v).into()),
                        ansi: meta.ansi,
                    },
                ))
            })
            .collect();
        Self {
            builtin,
            custom: BTreeMap::new(),
        }
    }

    pub(crate) fn is_custom(&self, id: &str) -> bool {
        self.custom.contains_key(id)
    }

    pub(crate) fn get(&self, id: &str) -> Option<&Scheme> {
        // User packs override built-ins with the same id (e.g. while iterating on a copy).
        self.custom.get(id).or_else(|| self.builtin.get(id))
    }

    pub(crate) fn matching(&self, query: &str) -> Vec<(&String, &Scheme)> {
        let query = query.trim().to_lowercase();
        let mut results: Vec<(&String, &Scheme)> = self
            .custom
            .iter()
            .filter(|(_, s)| s.matches_query(&query))
            .collect();
        results.extend(
            self.builtin.iter().filter(|(id, s)| {
                !self.custom.contains_key(id.as_str()) && s.matches_query(&query)
            }),
        );
        results
    }

    pub(crate) fn scheme_config(&self, id: &str) -> Option<Rc<ThemeConfig>> {
        self.get(id)
            .or_else(|| self.get(DARK_DEFAULT))
            .map(|entry| Rc::clone(&entry.config))
    }

    pub(crate) fn apply_scheme_and_font(
        scheme_config: &Rc<ThemeConfig>,
        config: &AppConfig,
        window: &mut Window,
        cx: &mut App,
    ) {
        let family = resolve_mono_font(&config.editor_font_family, installed_fonts(cx));
        // Keep Theme.font_size at the unscaled base rem. Per-window UI zoom lives only in
        // `window.rem_size` / `AppConfig::ui_scale` so sibling workspaces can diverge.
        let base_rem = px(16.);
        let window_rem = px(16. * config.ui_scale);
        Theme::update(cx, |theme| {
            theme.apply_config(scheme_config);
            theme.mono_font_family = family.into();
            theme.font_size = base_rem;
        });
        window.set_rem_size(window_rem);
    }

    pub(crate) fn replace_custom(&mut self, sets: Vec<(String, CustomThemeSet)>) {
        self.custom.clear();
        for (stem, set) in sets {
            let multiple = set.themes.len() > 1;
            for definition in set.themes {
                let raw = definition.config;
                let id = if multiple {
                    format!("{stem}/{}", raw.name)
                } else {
                    stem.clone()
                };
                if raw.name.is_empty() {
                    continue;
                }
                let fallback = if raw.mode.is_dark() {
                    &DEFAULT_DARK
                } else {
                    &DEFAULT_LIGHT
                };
                let Some(base) = self.builtin.get(fallback.id) else {
                    continue;
                };
                // Import only the color and syntax fields from external ThemeSets.
                let mut config = ThemeConfig::default();
                config.mode = raw.mode;
                config.name = raw.name;
                config.colors = raw.colors;
                config.highlight = raw.highlight.or_else(|| base.config.highlight.clone());
                let colors = &config.colors;
                let mut swatches = base.swatches;
                for (swatch, value) in swatches.iter_mut().zip([
                    &colors.background,
                    &colors.foreground,
                    &colors.primary,
                    &colors.secondary,
                ]) {
                    if let Some(color) = value.as_ref().and_then(|s| try_parse_color(s).ok()) {
                        *swatch = color;
                    }
                }
                let category = definition
                    .category
                    .unwrap_or_else(|| ThemeCategory::from_is_dark(config.mode.is_dark()));
                self.custom.insert(
                    id,
                    Scheme {
                        config: Rc::new(config),
                        category,
                        swatches,
                        accent: definition
                            .active_tab_accent
                            .as_ref()
                            .and_then(|c| try_parse_color(c).ok()),
                        ansi: definition.terminal_ansi.map_or(fallback.ansi, |values| {
                            TerminalAnsiPalette(values.map(Rgb24::value))
                        }),
                    },
                );
            }
        }
    }
}

#[derive(serde::Deserialize)]
pub(crate) struct CustomThemeSet {
    themes: Vec<CustomScheme>,
}

#[derive(serde::Deserialize)]
struct CustomScheme {
    #[serde(flatten)]
    config: ThemeConfig,
    category: Option<ThemeCategory>,
    active_tab_accent: Option<String>,
    terminal_ansi: Option<[Rgb24; 16]>,
}

fn read_themes(dir: &Path) -> io::Result<Vec<(String, CustomThemeSet)>> {
    let mut sets = Vec::new();
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        if path.extension().is_none_or(|ext| ext != "json") {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        match fs::read(&path).and_then(|bytes| Ok(serde_json::from_slice(&bytes)?)) {
            Ok(set) => sets.push((stem.to_owned(), set)),
            Err(err) => warn!(?path, ?err, "Ignoring unreadable theme"),
        }
    }
    Ok(sets)
}

// GPUI's watch_dir clears in-memory registrations and reads files on the foreground
// executor. Keep our built-ins and read complete ThemeSets on the background executor.
pub(crate) fn watch_themes_app(cx: &App) -> Task<()> {
    let directory = pack_directory("themes");
    cx.spawn(async move |cx| {
        let (tx, rx) = async_channel::bounded(1);
        let dir = directory.clone();
        let watch = cx
            .background_executor()
            .spawn(async move {
                fs::create_dir_all(&dir)?;
                let mut watch =
                    notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
                        if event.is_ok_and(|event| {
                            event.need_rescan()
                                || matches!(
                                    event.kind,
                                    EventKind::Create(_)
                                        | EventKind::Remove(_)
                                        | EventKind::Modify(_)
                                        | EventKind::Any
                                )
                        }) {
                            let _ = tx.try_send(());
                        }
                    })?;
                watch.watch(&dir, RecursiveMode::NonRecursive)?;
                Ok::<_, notify::Error>(watch)
            })
            .await;
        if let Err(err) = &watch {
            warn!(?err, "Could not watch user themes");
        }
        loop {
            let dir = directory.clone();
            match cx
                .background_executor()
                .spawn(async move { read_themes(&dir) })
                .await
            {
                Ok(sets) => {
                    cx.update(|cx| {
                        app_state::replace_custom_themes(sets, cx);
                    });
                }
                Err(err) => warn!(?err, "Could not load user themes"),
            }
            if watch.is_err() || rx.recv().await.is_err() {
                break;
            }
        }
    })
}

#[cfg(test)]
mod tests {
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
            serde_json::from_str(include_str!("../themes/creso-daylight.json"))?;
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
            serde_json::from_str(include_str!("../themes/creso-one-dark.json"))?;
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
        };
        catalog.replace_custom(read_themes(dir.path())?);

        assert!(catalog.is_custom(DEFAULT_DARK.id));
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
}
