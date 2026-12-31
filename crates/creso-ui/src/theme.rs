//! Color schemes registered with GPUI and the independent editor font preference.
use crate::app_state;
use creso_core::{
    AppConfig, resolve_mono_font,
    theme::{
        BUILTIN_THEMES, DARK_DEFAULT, DEFAULT_DARK, DEFAULT_LIGHT, Rgb24, TerminalAnsiPalette,
        ThemeCategory,
    },
};
use creso_kit::component::{Theme, ThemeConfig, ThemeRegistry, ThemeSet, try_parse_color};
use creso_kit::{App, Hsla, Task, Window, rgb};
use notify::{EventKind, RecursiveMode, Watcher};
use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
    rc::Rc,
    sync::OnceLock,
};
use tracing::warn;

pub(crate) const FILES: &[&str] = &[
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
            || creso_i18n::library_text(self.category.label())
                .to_lowercase()
                .contains(query)
    }
}

pub(crate) struct ThemeCatalog {
    builtin: BTreeMap<String, Scheme>,
    custom: BTreeMap<String, Scheme>,
    /// Themes of enabled theme packages, with the `(id, version)` list they were read for.
    packaged: BTreeMap<String, Scheme>,
    packaged_key: Vec<(String, String)>,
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
            packaged: BTreeMap::new(),
            packaged_key: Vec::new(),
        }
    }

    /// The badge a theme gets in the picker: `None` for built-in themes.
    pub(crate) fn origin(&self, id: &str) -> Option<&'static str> {
        if self.custom.contains_key(id) {
            Some(tr!("app.theme.user"))
        } else if self.packaged.contains_key(id) {
            Some(tr!("app.theme.extension"))
        } else {
            None
        }
    }

    pub(crate) fn get(&self, id: &str) -> Option<&Scheme> {
        // User packs override built-ins with the same id (e.g. while iterating on a copy).
        self.custom
            .get(id)
            .or_else(|| self.packaged.get(id))
            .or_else(|| self.builtin.get(id))
    }

    pub(crate) fn matching(&self, query: &str) -> Vec<(&String, &Scheme)> {
        let query = query.trim().to_lowercase();
        let mut results: Vec<(&String, &Scheme)> = self
            .custom
            .iter()
            .filter(|(_, s)| s.matches_query(&query))
            .collect();
        results.extend(
            self.packaged.iter().filter(|(id, s)| {
                !self.custom.contains_key(id.as_str()) && s.matches_query(&query)
            }),
        );
        results.extend(self.builtin.iter().filter(|(id, s)| {
            !self.custom.contains_key(id.as_str())
                && !self.packaged.contains_key(id.as_str())
                && s.matches_query(&query)
        }));
        results
    }

    pub(crate) fn scheme_config(&self, id: &str) -> Option<Rc<ThemeConfig>> {
        self.get(id)
            .or_else(|| self.get(DARK_DEFAULT))
            .map(|entry| Rc::clone(&entry.config))
    }

    /// Returns the active-tab accent of theme `id`, if it has one.
    pub(crate) fn accent(&self, id: &str) -> Option<Hsla> {
        self.get(id).and_then(|scheme| scheme.accent)
    }

    pub(crate) fn apply_scheme_and_font(
        scheme_config: &Rc<ThemeConfig>,
        theme_id: &str,
        config: &AppConfig,
        window: &mut Window,
        cx: &mut App,
    ) {
        let family = resolve_mono_font(&config.editor_font_family, installed_fonts(cx));
        // Keep Theme.font_size at the unscaled base rem. Per-window UI zoom lives only in
        // `window.rem_size` / `AppConfig::ui_scale` so sibling workspaces can diverge.
        let base_rem = crate::ui_scale::rem_for_scale(creso_core::DEFAULT_UI_SCALE);
        Theme::update(cx, |theme| {
            theme.apply_config(scheme_config);
            show_unchecked_switch_track(theme, scheme_config);
            chrome::apply_chrome_fallbacks(theme, scheme_config);
            theme.mono_font_family = family.into();
            theme.font_size = base_rem;
        });
        crate::ui_scale::apply(config.ui_scale, window, cx);
        crate::remote_bridge::RemoteService::sync_host_theme(theme_id, cx);
    }

    pub(crate) fn replace_custom(&mut self, sets: Vec<(String, CustomThemeSet)>) {
        self.custom = self.build_schemes(sets);
    }

    fn build_schemes(&self, sets: Vec<(String, CustomThemeSet)>) -> BTreeMap<String, Scheme> {
        let mut schemes = BTreeMap::new();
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
                    .additions
                    .category
                    .unwrap_or_else(|| ThemeCategory::from_is_dark(config.mode.is_dark()));
                schemes.insert(
                    id,
                    Scheme {
                        config: Rc::new(config),
                        category,
                        swatches,
                        accent: definition
                            .additions
                            .active_tab_accent
                            .as_ref()
                            .and_then(|c| try_parse_color(c).ok()),
                        ansi: definition
                            .additions
                            .terminal_ansi
                            .map_or(fallback.ansi, |values| {
                                TerminalAnsiPalette(values.map(Rgb24::value))
                            }),
                    },
                );
            }
        }
        schemes
    }
}

/// Gives switches a visible track while off. Without a `switch.background` in the theme, the
/// track falls back to `secondary.active`, which is close to the background, and the thumb has
/// the background color, so an unchecked switch almost disappeared.
fn show_unchecked_switch_track(theme: &mut Theme, config: &ThemeConfig) {
    if config.colors.switch.is_some() {
        return;
    }
    let track = theme.muted_foreground.opacity(0.5);
    theme.switch = track;
    theme.tokens.switch = track.into();
}

/// The themes of one theme file.
pub(crate) struct CustomThemeSet {
    themes: Vec<CustomScheme>,
}

impl CustomThemeSet {
    /// Reads a theme file: the kit's part of every theme, then the app's additions to it.
    fn from_json(text: &str) -> serde_json::Result<Self> {
        let configs = ThemeSet::from_json(text)?.themes;
        let additions = serde_json::from_str::<SchemeAdditionsSet>(text)?.themes;
        let themes = configs
            .into_iter()
            .zip(additions)
            .map(|(config, additions)| CustomScheme { config, additions })
            .collect();
        Ok(Self { themes })
    }
}

struct CustomScheme {
    config: ThemeConfig,
    additions: SchemeAdditions,
}

#[derive(serde::Deserialize)]
struct SchemeAdditionsSet {
    themes: Vec<SchemeAdditions>,
}

/// What a theme file can set beyond the kit's [`ThemeConfig`].
#[derive(serde::Deserialize)]
struct SchemeAdditions {
    category: Option<ThemeCategory>,
    active_tab_accent: Option<String>,
    terminal_ansi: Option<[Rgb24; 16]>,
}

#[expect(
    clippy::disallowed_methods,
    reason = "only called from background executor tasks or worker threads"
)]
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
        match fs::read_to_string(&path).and_then(|text| Ok(CustomThemeSet::from_json(&text)?)) {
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
    cx.spawn(
        #[expect(clippy::disallowed_methods, reason = "runs on the background executor")]
        async move |cx| {
            let (tx, rx) = async_channel::bounded(1);
            let dir = directory.clone();
            let watch = cx
                .background_executor()
                .spawn(async move {
                    fs::create_dir_all(&dir)?;
                    // The folder is read once and not watched in tests: on macOS the watcher
                    // delivers events from its own thread, which the test scheduler rejects.
                    if cfg!(test) {
                        return Err(notify::Error::generic("theme watching is off in tests"));
                    }
                    let mut watch = notify::recommended_watcher(
                        move |event: notify::Result<notify::Event>| {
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
                        },
                    )?;
                    watch.watch(&dir, RecursiveMode::NonRecursive)?;
                    Ok::<_, notify::Error>(watch)
                })
                .await;
            if let Err(err) = &watch
                && !cfg!(test)
            {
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
        },
    )
}

mod chrome;
mod packages;
pub(crate) use packages::{PackageKey, sync_package_themes};

#[cfg(test)]
pub(crate) mod tests;
