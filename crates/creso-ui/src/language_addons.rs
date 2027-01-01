//! Shared language installation state and dynamic Tree-sitter registration.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use creso_core::language_addons::{
    ADDONS, AddonError, AddonGrammar, AddonGrammarMetadata, AddonIcons, AddonSpec, LanguageAddon,
    Pack, aliases,
};
use creso_extensions::addons::{Release, StoreCatalog};
use creso_kit::component::highlighter::{GrammarConfig, LanguageRegistry};
use creso_kit::{App, BorrowAppContext, Global, SharedString};
use creso_ui_shared::icon_pack_registry::LanguageIcons;
use thiserror::Error;
use tree_sitter::{Parser, Query, WasmStore, wasmtime::Engine};

use crate::theme::pack_directory;

mod symbols;

#[derive(Debug)]
pub(crate) enum AddonState {
    Loading,
    Available,
    Installing,
    Updating(String),
    Installed {
        version: String,
        operation_error: Option<String>,
    },
    Removing(String),
    Failed(String),
}

#[derive(Default)]
pub(crate) struct LanguageAddons {
    states: BTreeMap<&'static str, AddonState>,
    extra: BTreeMap<&'static str, &'static Pack>,
    icons: Arc<LanguageIcons>,
    ready: bool,
    pub(crate) catalog: Option<Arc<StoreCatalog>>,
}

impl Global for LanguageAddons {}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct InstalledLanguage {
    version: String,
    pub(crate) pack: Option<&'static Pack>,
}

impl LanguageAddons {
    pub(crate) const fn ready(&self) -> bool {
        self.ready
    }

    pub(crate) fn icons(&self) -> Arc<LanguageIcons> {
        Arc::clone(&self.icons)
    }

    pub(crate) fn status(&self, id: &str) -> &AddonState {
        self.states.get(id).unwrap_or(if self.ready {
            &AddonState::Available
        } else {
            &AddonState::Loading
        })
    }

    pub(crate) fn specs(&self) -> impl Iterator<Item = &'static AddonSpec> + '_ {
        ADDONS
            .iter()
            .chain(self.extra.values().map(|pack| pack.spec()))
    }

    pub(crate) fn suggested(&self, path: &Path) -> Option<&'static AddonSpec> {
        let extension = path.extension()?.to_str()?;
        self.extra
            .values()
            .find(|pack| pack.matches(extension))
            .map(|pack| pack.spec())
    }

    fn offers(packs: impl Iterator<Item = &'static Pack>) -> BTreeMap<&'static str, &'static Pack> {
        let mut extra = BTreeMap::new();
        // Catalog releases are sorted newest first. Keep local-only packs removable.
        for pack in packs.chain(Pack::all()) {
            extra.entry(pack.spec().id).or_insert(pack);
        }
        extra
    }

    pub(crate) fn catalog_loaded(catalog: &Arc<StoreCatalog>, cx: &mut App) {
        if cx
            .global::<Self>()
            .catalog
            .as_ref()
            .is_some_and(|old| Arc::ptr_eq(old, catalog))
        {
            return;
        }
        let extra = Self::offers(
            catalog
                .releases()
                .iter()
                .filter_map(|release| release.language),
        );
        cx.update_global::<Self, _>(|addons, _| {
            addons.extra = extra;
            addons.catalog = Some(Arc::clone(catalog));
        });
    }

    /// Only idle, installed packs can enter an update batch. Recheck on dequeue too.
    pub(crate) fn updates<'a>(
        &self,
        catalog: &'a StoreCatalog,
    ) -> impl Iterator<Item = (&'static AddonSpec, &'a Release)> {
        self.specs().filter_map(move |spec| {
            let state = self.status(spec.id);
            if !matches!(state, AddonState::Installed { .. }) {
                return None;
            }
            let release = catalog.language_release(spec.id)?;
            state
                .update_from(&release.manifest)
                .map(|_| (spec, release))
        })
    }

    pub(crate) fn installed(&self) -> HashMap<&'static str, InstalledLanguage> {
        self.states
            .iter()
            .filter_map(|(&id, state)| match state {
                AddonState::Installed { version, .. }
                | AddonState::Updating(version)
                | AddonState::Removing(version) => Some((
                    id,
                    InstalledLanguage {
                        version: version.clone(),
                        pack: Pack::installed(id),
                    },
                )),
                _ => None,
            })
            .collect()
    }

    pub(crate) fn can_install_all(&self) -> bool {
        !self.states.values().any(|status| {
            matches!(
                status,
                AddonState::Installing | AddonState::Removing(_) | AddonState::Updating(_)
            )
        }) && self.specs().any(|spec| self.status(spec.id).can_install())
    }

    pub(crate) fn init(cx: &mut App) {
        cx.set_global(Self::default());
        cx.spawn(async move |cx| {
            let (states, icons, local) = cx
                .background_executor()
                .spawn(async {
                    // GPUI includes a JSON parser internally even without optional grammar features.
                    disable_grammar("json");
                    let directory = pack_directory("languages");
                    let local = Pack::discover(&directory).unwrap_or_else(|error| {
                        tracing::warn!(%error, "could not list installed languages");
                        Vec::new()
                    });
                    let mut states = BTreeMap::new();
                    let mut icons = LanguageIcons::default();
                    for spec in ADDONS.iter().chain(local.iter().map(|pack| pack.spec())) {
                        let (state, addon_icons) = load(spec, &directory);
                        icons.set(spec.id, &addon_icons);
                        states.insert(spec.id, state);
                    }
                    (states, icons, local)
                })
                .await;
            cx.update(|cx| {
                cx.update_global::<Self, _>(|addons, _| {
                    for pack in local {
                        addons.extra.entry(pack.spec().id).or_insert(pack);
                    }
                    addons.states = states;
                    addons.icons = Arc::new(icons);
                    addons.ready = true;
                });
            });
        })
        .detach();
    }

    pub(crate) fn install(spec: &'static AddonSpec, cx: &mut App) {
        Self::install_packages(vec![spec], cx);
    }

    pub(crate) fn install_all(cx: &mut App) {
        if cx.global::<Self>().can_install_all() {
            Self::install_packages(cx.global::<Self>().specs().collect(), cx);
        }
    }

    fn install_packages(mut pending: Vec<&'static AddonSpec>, cx: &mut App) {
        let addons = cx.global::<Self>();
        pending.retain(|spec| addons.status(spec.id).can_install());
        if pending.is_empty() {
            return;
        }
        cx.update_global::<Self, _>(|addons, _| {
            for spec in &pending {
                addons.states.insert(spec.id, AddonState::Installing);
            }
        });
        cx.spawn(async move |cx| {
            let catalog = cx
                .background_executor()
                .spawn(async {
                    StoreCatalog::fetch()
                        .map(Arc::new)
                        .map_err(|error| error.to_string())
                })
                .await;
            for spec in pending {
                let result = match &catalog {
                    Ok(catalog) => {
                        let catalog = Arc::clone(catalog);
                        cx.background_executor()
                            .spawn(async move {
                                let release =
                                    catalog.language_release(spec.id).ok_or_else(|| {
                                        tr!("extensions.language_addons.is_unavailable_in_the_extension", spec = spec.name)
                                    })?;
                                let spec = release.language.map_or(spec, Pack::spec);
                                let package = download_extension(&catalog, release, spec)?;
                                activate_package(
                                    package,
                                    Some((spec, &pack_directory("languages"))),
                                )
                                .map_err(|error| error.to_string())
                            })
                            .await
                    }
                    Err(error) => Err(error.clone()),
                };
                let (state, icons) = match result {
                    Ok((version, icons)) => (AddonState::installed(version), Some(icons)),
                    Err(error) => (AddonState::Failed(error), None),
                };
                cx.update(|cx| {
                    cx.update_global::<Self, _>(|addons, _| {
                        addons.states.insert(spec.id, state);
                        if let Some(icons) = icons {
                            addons.set_icons(spec.id, &icons);
                        }
                    });
                });
            }
        })
        .detach();
    }

    pub(crate) fn update(
        spec: &'static AddonSpec,
        catalog: Arc<StoreCatalog>,
        release: Release,
        cx: &mut App,
    ) -> Option<creso_kit::Task<Option<String>>> {
        let version = cx
            .global::<Self>()
            .status(spec.id)
            .update_from(&release.manifest)?
            .to_owned();
        Self::set_status(spec.id, AddonState::Updating(version.clone()), cx);
        Some(cx.spawn(async move |cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let spec = release.language.map_or(spec, Pack::spec);
                    let package = download_extension(&catalog, &release, spec)?;
                    activate_package(package, Some((spec, &pack_directory("languages"))))
                        .map_err(|error| error.to_string())
                })
                .await;
            let failure = result.as_ref().err().cloned();
            let (state, icons) = match result {
                Ok((version, icons)) => (AddonState::installed(version), Some(icons)),
                Err(error) => (
                    AddonState::Installed {
                        version,
                        operation_error: Some(error),
                    },
                    None,
                ),
            };
            cx.update(|cx| {
                cx.update_global::<Self, _>(|addons, _| {
                    addons.states.insert(spec.id, state);
                    if let Some(icons) = icons {
                        addons.set_icons(spec.id, &icons);
                    }
                });
            });
            failure
        }))
    }

    pub(crate) fn remove(spec: &'static AddonSpec, cx: &mut App) {
        let AddonState::Installed { version, .. } = cx.global::<Self>().status(spec.id) else {
            return;
        };
        let version = version.clone();
        Self::set_status(spec.id, AddonState::Removing(version.clone()), cx);
        cx.spawn(async move |cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    LanguageAddon::remove(spec, &pack_directory("languages"))?;
                    if spec.definition.is_some() {
                        Pack::deactivate(spec.id);
                        creso_projects::set_pack_symbol_query(spec.id, None);
                    }
                    for key in spec.keys {
                        disable_grammar(key);
                    }
                    Ok::<(), AddonError>(())
                })
                .await;
            let (state, removed) = match result {
                Ok(()) => (AddonState::Available, true),
                Err(err) => (
                    AddonState::Installed {
                        version,
                        operation_error: Some(err.to_string()),
                    },
                    false,
                ),
            };
            cx.update(|cx| {
                cx.update_global::<Self, _>(|addons, _| {
                    addons.states.insert(spec.id, state);
                    if removed {
                        addons.remove_icons(spec.id);
                    }
                });
            });
        })
        .detach();
    }

    fn set_icons(&mut self, id: &str, icons: &AddonIcons) {
        let mut next = (*self.icons).clone();
        if next.set(id, icons) {
            self.icons = Arc::new(next);
        }
    }

    fn remove_icons(&mut self, id: &str) {
        let mut next = (*self.icons).clone();
        if next.remove(id) {
            self.icons = Arc::new(next);
        }
    }

    fn set_status(id: &'static str, state: AddonState, cx: &mut App) {
        cx.update_global::<Self, _>(|addons, _| {
            addons.states.insert(id, state);
        });
    }
}

impl AddonState {
    pub(crate) fn update_from(
        &self,
        offered: &creso_extensions::addons::AddonManifest,
    ) -> Option<&str> {
        let Self::Installed { version, .. } = self else {
            return None;
        };
        (offered.version > version.parse().ok()?).then_some(version)
    }

    pub(crate) const fn can_install(&self) -> bool {
        matches!(self, Self::Available | Self::Failed(_))
    }

    /// Whether a version of it is on this computer, also while that changes.
    pub(crate) const fn on_computer(&self) -> bool {
        matches!(
            self,
            Self::Installed { .. } | Self::Updating(_) | Self::Removing(_)
        )
    }

    const fn installed(version: String) -> Self {
        Self::Installed {
            version,
            operation_error: None,
        }
    }
}

#[derive(Debug, Error)]
enum GrammarError {
    #[error(transparent)]
    Package(#[from] AddonError),
    #[error("Invalid grammar: {0}")]
    Wasm(#[from] tree_sitter::WasmError),
    #[error("Incompatible grammar: {0}")]
    Language(#[from] tree_sitter::LanguageError),
    #[error("Invalid highlighting rules: {0}")]
    Query(#[from] tree_sitter::QueryError),
}

fn load(spec: &'static AddonSpec, directory: &Path) -> (AddonState, AddonIcons) {
    match load_package_lazy(spec, directory) {
        Ok(Some((version, icons))) => (AddonState::installed(version), icons),
        Ok(None) => (AddonState::Available, AddonIcons::default()),
        Err(err) => (AddonState::Failed(err.to_string()), AddonIcons::default()),
    }
}

/// Registers an installed language package lazily using only its manifest and `.scm` queries.
///
/// The `.wasm` grammar is read from disk and JIT-compiled by Wasmtime only on the first parse
/// request for that language, avoiding compiling ~25+ unused grammars at application startup.
fn load_package_lazy(
    spec: &'static AddonSpec,
    directory: &Path,
) -> Result<Option<(String, AddonIcons)>, GrammarError> {
    let Some(metadata) = LanguageAddon::load_metadata(spec, directory)? else {
        return Ok(None);
    };
    let dir: Arc<PathBuf> = Arc::new(directory.to_path_buf());
    for grammar_meta in metadata.grammars {
        register_lazy_grammar(spec, grammar_meta, Arc::clone(&dir));
    }
    if let Some(definition) = spec.definition {
        Pack::describe(spec.id, Some(definition))?.activate();
    }
    Ok(Some((metadata.version, metadata.icons)))
}

fn register_lazy_grammar(
    spec: &'static AddonSpec,
    meta: AddonGrammarMetadata,
    directory: Arc<PathBuf>,
) {
    let key = meta.key;
    let config = GrammarConfig {
        name: SharedString::from(key),
        language: None,
        highlights: SharedString::from(meta.highlights),
        injections: SharedString::from(meta.injections),
        locals: SharedString::from(meta.locals),
    };
    let compiled: Arc<OnceLock<Result<tree_sitter::Language, String>>> = Arc::new(OnceLock::new());
    let language = move || {
        compiled
            .get_or_init(|| load_and_compile_wasm_language(spec, key, &directory))
            .clone()
    };
    if let Some(tags) = meta.symbols {
        creso_projects::set_pack_symbol_query(
            key,
            Some(symbols::lazy(key, tags, language.clone())),
        );
    }
    let registry = LanguageRegistry::singleton();
    registry.register_parser_factory(
        key,
        Arc::new(move || {
            let language = language().map_err(std::io::Error::other)?;
            Ok((new_parser()?, language))
        }),
    );
    registry.register(key, &config);
    for alias in aliases(key) {
        registry.register(alias, &config);
    }
}

fn grammar_entry_point(key: &str) -> String {
    if key == "csharp" {
        return "c_sharp".into();
    }
    key.replace('-', "_")
}

fn load_and_compile_wasm_language(
    spec: &AddonSpec,
    key: &'static str,
    directory: &Path,
) -> Result<tree_sitter::Language, String> {
    let wasm =
        LanguageAddon::load_grammar_wasm(spec, key, directory).map_err(|err| err.to_string())?;
    let mut store = WasmStore::new(engine()).map_err(|err| err.to_string())?;
    store
        .load_language(&grammar_entry_point(key), &wasm)
        .map_err(|err| err.to_string())
}

fn download_extension(
    catalog: &StoreCatalog,
    release: &Release,
    spec: &AddonSpec,
) -> Result<LanguageAddon, String> {
    let bytes = catalog
        .download(release)
        .map_err(|error| error.to_string())?;
    LanguageAddon::from_release(spec, bytes, &release.manifest.version.to_string())
        .map_err(|error| error.to_string())
}

fn activate_package(
    addon: LanguageAddon,
    installation: Option<(&AddonSpec, &Path)>,
) -> Result<(String, AddonIcons), GrammarError> {
    let configs = addon
        .grammars
        .iter()
        .map(compile_grammar)
        .collect::<Result<Vec<_>, _>>()?;
    if let Some((spec, directory)) = installation {
        addon.save(spec, directory)?;
    }
    for CompiledGrammar {
        key,
        config,
        grammar,
        tags,
    } in configs
    {
        if installation.is_some_and(|(spec, _)| spec.definition.is_some()) {
            creso_projects::set_pack_symbol_query(key, tags);
        }
        let registry = LanguageRegistry::singleton();
        registry
            .register_parser_factory(key, Arc::new(move || Ok((new_parser()?, grammar.clone()))));
        registry.register(key, &config);
        for alias in aliases(key) {
            registry.register(alias, &config);
        }
    }
    if let Some((spec, _)) = installation
        && let Some(definition) = spec.definition
    {
        Pack::describe(spec.id, Some(definition))?.activate();
    }
    Ok((addon.version, addon.icons))
}

fn disable_grammar(key: &str) {
    let registry = LanguageRegistry::singleton();
    // Plain text has no parser factory, even if the old key still has one registered.
    let plain = GrammarConfig::plain("text");
    registry.register(key, &plain);
    for alias in aliases(key) {
        registry.register(alias, &plain);
    }
    // Release the WASM grammar captured by the previous factory.
    registry.register_parser_factory(
        key,
        Arc::new(|| Err(std::io::Error::other("Language package is not installed").into())),
    );
}

fn engine() -> &'static Engine {
    static ENGINE: OnceLock<Engine> = OnceLock::new();
    ENGINE.get_or_init(Engine::default)
}

struct CompiledGrammar {
    key: &'static str,
    config: GrammarConfig,
    grammar: tree_sitter::Language,
    tags: Option<Arc<creso_projects::PackSymbolQuery>>,
}

fn compile_grammar(resource: &AddonGrammar) -> Result<CompiledGrammar, GrammarError> {
    let key = resource.key;
    let mut store = WasmStore::new(engine())?;
    let grammar = store.load_language(&grammar_entry_point(key), &resource.wasm)?;
    let mut parser = Parser::new();
    parser.set_wasm_store(store)?;
    parser.set_language(&grammar)?;
    let query = Query::new(
        &grammar,
        &format!(
            "{}\n{}\n{}",
            resource.injections, resource.locals, resource.highlights
        ),
    )?;
    if query.pattern_count() == 0 {
        return Err(AddonError::Invalid("the highlighting query is empty").into());
    }
    let config = GrammarConfig::new(
        key,
        grammar.clone(),
        &resource.highlights,
        &resource.injections,
        &resource.locals,
    );
    let tags = resource
        .symbols
        .as_deref()
        .map(|tags| symbols::compile(&grammar, tags))
        .transpose()?;
    Ok(CompiledGrammar {
        key,
        config,
        grammar,
        tags,
    })
}

fn new_parser() -> Result<Parser, GrammarError> {
    let mut parser = Parser::new();
    parser.set_wasm_store(WasmStore::new(engine())?)?;
    Ok(parser)
}

#[cfg(test)]
mod tests;
