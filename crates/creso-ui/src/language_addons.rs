//! Shared language installation state and dynamic Tree-sitter registration.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use creso_core::language_addons::{
    ADDONS, AddonError, AddonGrammar, AddonGrammarMetadata, AddonSpec, LanguageAddon,
};
use creso_extensions::addons::{Release, StoreCatalog};
use gpui_kit::component::highlighter::{GrammarConfig, LanguageRegistry};
use gpui_kit::{App, BorrowAppContext, Global, SharedString};
use thiserror::Error;
use tree_sitter::{Parser, Query, WasmStore, wasmtime::Engine};

use crate::theme::pack_directory;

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
pub(crate) struct LanguageAddons(BTreeMap<&'static str, AddonState>);

impl Global for LanguageAddons {}

impl LanguageAddons {
    pub(crate) fn status(&self, id: &str) -> &AddonState {
        self.0.get(id).unwrap_or(&AddonState::Loading)
    }

    pub(crate) fn installed(&self) -> HashMap<&'static str, String> {
        self.0
            .iter()
            .filter_map(|(&id, state)| match state {
                AddonState::Installed { version, .. }
                | AddonState::Updating(version)
                | AddonState::Removing(version) => Some((id, version.clone())),
                _ => None,
            })
            .collect()
    }

    pub(crate) fn can_install_all(&self) -> bool {
        !self.0.values().any(|status| {
            matches!(
                status,
                AddonState::Installing | AddonState::Removing(_) | AddonState::Updating(_)
            )
        }) && ADDONS.iter().any(|spec| self.status(spec.id).can_install())
    }

    pub(crate) fn init(cx: &mut App) {
        cx.set_global(Self::default());
        cx.spawn(async move |cx| {
            let states = cx
                .background_executor()
                .spawn(async {
                    // GPUI includes a JSON parser internally even without optional grammar features.
                    disable_grammar("json");
                    let directory = pack_directory("languages");
                    ADDONS
                        .iter()
                        .map(|spec| (spec.id, load(spec, &directory)))
                        .collect()
                })
                .await;
            cx.update(|cx| cx.set_global(Self(states)));
        })
        .detach();
    }

    pub(crate) fn install(spec: &'static AddonSpec, cx: &mut App) {
        Self::install_packages(std::iter::once(spec), cx);
    }

    pub(crate) fn install_all(cx: &mut App) {
        if cx.global::<Self>().can_install_all() {
            Self::install_packages(ADDONS.iter(), cx);
        }
    }

    fn install_packages(specs: impl Iterator<Item = &'static AddonSpec>, cx: &mut App) {
        let addons = cx.global::<Self>();
        let pending: Vec<_> = specs
            .filter(|spec| addons.status(spec.id).can_install())
            .collect();
        if pending.is_empty() {
            return;
        }
        cx.update_global::<Self, _>(|addons, _| {
            for spec in &pending {
                addons.0.insert(spec.id, AddonState::Installing);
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
                                        format!(
                                            "{} is unavailable in the extension catalog",
                                            spec.name
                                        )
                                    })?;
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
                let state = result.map_or_else(AddonState::Failed, AddonState::installed);
                cx.update(|cx| Self::set_status(spec.id, state, cx));
            }
        })
        .detach();
    }

    pub(crate) fn update(
        spec: &'static AddonSpec,
        catalog: Arc<StoreCatalog>,
        release: Release,
        cx: &mut App,
    ) {
        let AddonState::Installed { version, .. } = cx.global::<Self>().status(spec.id) else {
            return;
        };
        let version = version.clone();
        Self::set_status(spec.id, AddonState::Updating(version.clone()), cx);
        cx.spawn(async move |cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let package = download_extension(&catalog, &release, spec)?;
                    activate_package(package, Some((spec, &pack_directory("languages"))))
                        .map_err(|error| error.to_string())
                })
                .await;
            let state = match result {
                Ok(version) => AddonState::installed(version),
                Err(error) => AddonState::Installed {
                    version,
                    operation_error: Some(error),
                },
            };
            cx.update(|cx| Self::set_status(spec.id, state, cx));
        })
        .detach();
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
                    for key in spec.keys {
                        disable_grammar(key);
                    }
                    Ok::<(), AddonError>(())
                })
                .await;
            let state = match result {
                Ok(()) => AddonState::Available,
                Err(err) => AddonState::Installed {
                    version,
                    operation_error: Some(err.to_string()),
                },
            };
            cx.update(|cx| Self::set_status(spec.id, state, cx));
        })
        .detach();
    }

    fn set_status(id: &'static str, state: AddonState, cx: &mut App) {
        cx.update_global::<Self, _>(|addons, _| {
            addons.0.insert(id, state);
        });
    }
}

impl AddonState {
    pub(crate) const fn can_install(&self) -> bool {
        matches!(self, Self::Available | Self::Failed(_))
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

fn load(spec: &'static AddonSpec, directory: &Path) -> AddonState {
    match load_package_lazy(spec, directory) {
        Ok(Some(version)) => AddonState::installed(version),
        Ok(None) => AddonState::Available,
        Err(err) => AddonState::Failed(err.to_string()),
    }
}

/// Registers an installed language package lazily using only its manifest and `.scm` queries.
///
/// The `.wasm` grammar is read from disk and JIT-compiled by Wasmtime only on the first parse
/// request for that language, avoiding compiling ~25+ unused grammars at application startup.
fn load_package_lazy(
    spec: &'static AddonSpec,
    directory: &Path,
) -> Result<Option<String>, GrammarError> {
    let Some(metadata) = LanguageAddon::load_metadata(spec, directory)? else {
        return Ok(None);
    };
    let dir: Arc<PathBuf> = Arc::new(directory.to_path_buf());
    for grammar_meta in metadata.grammars {
        register_lazy_grammar(spec, grammar_meta, Arc::clone(&dir));
    }
    Ok(Some(metadata.version))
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
        injection_languages: Vec::new(),
        highlights: SharedString::from(meta.highlights),
        injections: SharedString::from(meta.injections),
        locals: SharedString::from(meta.locals),
    };
    let compiled: Arc<OnceLock<Result<tree_sitter::Language, String>>> = Arc::new(OnceLock::new());
    let registry = LanguageRegistry::singleton();
    registry.register_parser_factory(
        key,
        Arc::new(move || {
            let language = compiled
                .get_or_init(|| load_and_compile_wasm_language(spec, key, &directory))
                .as_ref()
                .map_err(|err| std::io::Error::other(err.clone()))?
                .clone();
            Ok((new_parser()?, language))
        }),
    );
    registry.register(key, &config);
    for alias in aliases(key) {
        registry.register(alias, &config);
    }
}

fn load_and_compile_wasm_language(
    spec: &AddonSpec,
    key: &'static str,
    directory: &Path,
) -> Result<tree_sitter::Language, String> {
    let wasm =
        LanguageAddon::load_grammar_wasm(spec, key, directory).map_err(|err| err.to_string())?;
    let mut store = WasmStore::new(engine()).map_err(|err| err.to_string())?;
    let entry_point = if key == "csharp" { "c_sharp" } else { key };
    store
        .load_language(entry_point, &wasm)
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
) -> Result<String, GrammarError> {
    let configs = addon
        .grammars
        .iter()
        .map(compile_grammar)
        .collect::<Result<Vec<_>, _>>()?;
    if let Some((spec, directory)) = installation {
        addon.save(spec, directory)?;
    }
    for (key, config, grammar) in configs {
        let registry = LanguageRegistry::singleton();
        registry
            .register_parser_factory(key, Arc::new(move || Ok((new_parser()?, grammar.clone()))));
        registry.register(key, &config);
        for alias in aliases(key) {
            registry.register(alias, &config);
        }
    }
    Ok(addon.version)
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

fn compile_grammar(
    resource: &AddonGrammar,
) -> Result<(&'static str, GrammarConfig, tree_sitter::Language), GrammarError> {
    let key = resource.key;
    let mut store = WasmStore::new(engine())?;
    let entry_point = if key == "csharp" { "c_sharp" } else { key };
    let grammar = store.load_language(entry_point, &resource.wasm)?;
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
        Vec::new(),
        &resource.highlights,
        &resource.injections,
        &resource.locals,
    );
    Ok((key, config, grammar))
}

fn new_parser() -> Result<Parser, GrammarError> {
    let mut parser = Parser::new();
    parser.set_wasm_store(WasmStore::new(engine())?)?;
    Ok(parser)
}

const fn aliases(key: &str) -> &'static [&'static str] {
    // Used by embedded languages such as Markdown code fences.
    match key.as_bytes() {
        b"bash" => &["sh", "shell"],
        b"cpp" => &["c++", "cc", "cxx"],
        b"csharp" => &["c#", "cs", "c_sharp"],
        b"css" => &["scss"],
        b"dockerfile" => &["docker", "containerfile"],
        b"hcl" => &["terraform", "tf", "tfvars"],
        b"html" => &["htm", "svg"],
        b"xml" => &["xlf", "xliff"],
        b"javascript" => &["js", "jsx", "mjs", "cjs"],
        b"json" => &["jsonc"],
        b"kotlin" => &["kt", "kts"],
        b"make" => &["makefile"],
        b"markdown" => &["md", "mdx"],
        b"python" => &["py"],
        b"ruby" => &["rb"],
        b"rust" => &["rs"],
        b"typescript" => &["ts"],
        b"yaml" => &["yml"],
        b"zig" => &["zon"],
        _ => &[],
    }
}

#[cfg(test)]
mod tests {
    use std::{env, io, path::PathBuf};

    use gpui_kit::component::highlighter::SyntaxHighlighter;
    use gpui_kit::component::input::HighlightStyleResolver;
    use gpui_kit::{HighlightStyle, rgb};

    use super::{ADDONS, load_package_lazy};

    struct TestColors;

    impl HighlightStyleResolver for TestColors {
        fn style(&self, _: &str) -> Option<HighlightStyle> {
            Some(HighlightStyle {
                color: Some(rgb(0x35_92_ff).into()),
                ..HighlightStyle::default()
            })
        }
    }

    #[test]
    #[ignore = "downloads the signed public extension catalog and a Python package"]
    fn signed_catalog_downloads_language_extension() -> Result<(), Box<dyn std::error::Error>> {
        let catalog = super::StoreCatalog::fetch()?;
        let spec = super::ADDONS
            .iter()
            .find(|spec| spec.id == "python")
            .ok_or("missing Python spec")?;
        let release = catalog
            .language_release(spec.id)
            .ok_or("missing Python release")?;
        let package = super::download_extension(&catalog, release, spec)?;
        let directory = tempfile::tempdir()?;
        super::activate_package(package, Some((spec, directory.path())))?;
        assert!(super::LanguageAddon::load(spec, directory.path())?.is_some());
        Ok(())
    }

    #[test]
    #[ignore = "requires the generated release archives in CRESO_ADDON_DIR"]
    fn release_archives_lazy_startup_skips_wasm_compile() -> Result<(), Box<dyn std::error::Error>>
    {
        let directory = env::var_os("CRESO_ADDON_DIR")
            .map(PathBuf::from)
            .ok_or_else(|| {
                io::Error::other("Set CRESO_ADDON_DIR to the release output directory")
            })?;
        for spec in ADDONS {
            let version = load_package_lazy(spec, &directory)
                .map_err(|err| io::Error::other(format!("{}: {err}", spec.id)))?;
            assert!(version.is_some(), "Missing {}.zip", spec.id);
        }
        Ok(())
    }

    #[test]
    #[ignore = "requires the generated release archives in CRESO_ADDON_DIR"]
    fn release_archives_load_and_highlight() -> Result<(), Box<dyn std::error::Error>> {
        let directory = env::var_os("CRESO_ADDON_DIR")
            .map(PathBuf::from)
            .ok_or_else(|| {
                io::Error::other("Set CRESO_ADDON_DIR to the release output directory")
            })?;
        for spec in ADDONS {
            let version = load_package_lazy(spec, &directory)
                .map_err(|err| io::Error::other(format!("{}: {err}", spec.id)))?;
            assert!(version.is_some(), "Missing {}.zip", spec.id);
        }

        for (key, source) in [
            ("c", "int main(void) { return 0; }\n"),
            (
                "cpp",
                "template <typename T> T twice(T x) { return x + x; }\n",
            ),
            ("csharp", "public class Main { public int Value => 1; }\n"),
            ("java", "public class Example { int value = 1; }\n"),
            ("kotlin", "fun greet(name: String) = \"Hello, $name\"\n"),
            ("swift", "func square(_ n: Int) -> Int { n * n }\n"),
            ("ruby", "def greet(name)\n  puts name\nend\n"),
            ("lua", "local function twice(x) return x * 2 end\n"),
            ("zig", "pub fn square(n: u32) u32 { return n * n; }\n"),
            ("dockerfile", "FROM alpine:3\nRUN echo hello\n"),
            (
                "hcl",
                "resource \"example\" \"main\" {\n  enabled = true\n}\n",
            ),
            ("make", "all: build\n\t@echo hello\n"),
            (
                "cmake",
                "cmake_minimum_required(VERSION 3.20)\nproject(MyApp LANGUAGES C)\n",
            ),
        ] {
            let mut highlighter = SyntaxHighlighter::new(key);
            assert_eq!(highlighter.language().as_ref(), key);
            assert!(highlighter.update(None, &source.into(), None), "{key}");
            assert!(
                highlighter
                    .tree()
                    .is_some_and(|tree| !tree.root_node().has_error()),
                "{key}"
            );
            assert!(
                highlighter
                    .styles(&(0..source.len()), &TestColors)
                    .iter()
                    .any(|(_, style)| style.color.is_some()),
                "{key}"
            );
        }
        Ok(())
    }
}
