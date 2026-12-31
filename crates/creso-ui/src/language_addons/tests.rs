use std::fmt::Write as _;
use std::{env, io, path::PathBuf, time::Duration};

use creso_kit::component::highlighter::SyntaxHighlighter;
use creso_kit::component::input::HighlightStyleResolver;
use creso_kit::{HighlightStyle, rgb};

use super::{ADDONS, load_package_lazy};

mod dynamic;

#[test]
fn language_updates_require_an_idle_install_and_a_newer_version() -> serde_json::Result<()> {
    use super::AddonState;
    let offered = serde_json::from_value(serde_json::json!({
        "id": "creso.language-blood", "name": "Blood", "description": "",
        "version": "1.0.10", "api_version": 1, "kind": "language"
    }))?;
    let old = String::from("1.0.9");
    for state in [
        AddonState::Loading,
        AddonState::Available,
        AddonState::Installing,
        AddonState::Updating(old.clone()),
        AddonState::Removing(old.clone()),
        AddonState::Failed("invalid zip".into()),
        AddonState::installed("invalid".into()),
        AddonState::installed("1.0.10".into()),
        AddonState::installed("1.1.0".into()),
    ] {
        assert_eq!(state.update_from(&offered), None, "{state:?}");
    }
    let retry = AddonState::Installed {
        version: old,
        operation_error: Some("offline".into()),
    };
    assert_eq!(retry.update_from(&offered), Some("1.0.9"));
    Ok(())
}

#[test]
#[ignore = "downloads the signed public extension catalog and Blood package"]
fn signed_catalog_blood_update_leaves_the_list_after_install()
-> Result<(), Box<dyn std::error::Error>> {
    use super::{AddonState, LanguageAddons, StoreCatalog};
    let catalog = StoreCatalog::fetch()?;
    let mut store = LanguageAddons::default();
    store
        .states
        .insert("blood", AddonState::installed("1.0.0".into()));
    let updates: Vec<_> = store.updates(&catalog).collect();
    let [(spec, release)] = updates.as_slice() else {
        return Err("expected only Blood".into());
    };
    assert_eq!(spec.id, "blood");
    assert_eq!(release.manifest.id, "creso.language-blood");
    let directory = tempfile::tempdir()?;
    let package = super::download_extension(&catalog, release, spec)?;
    super::activate_package(package, Some((spec, directory.path())))?;
    let (installed, _) = super::load(spec, directory.path());
    assert!(matches!(&installed, AddonState::Installed { version, .. }
        if *version == release.manifest.version.to_string()));
    store.states.insert("blood", installed);
    assert_eq!(store.updates(&catalog).count(), 0);
    Ok(())
}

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

/// Run before an app release: a pack that is not published yet cannot be installed.
#[test]
#[ignore = "downloads the signed public extension catalog"]
fn signed_catalog_has_every_language_pack() -> Result<(), Box<dyn std::error::Error>> {
    let catalog = super::StoreCatalog::fetch()?;
    let missing: Vec<_> = ADDONS
        .iter()
        .filter(|spec| catalog.language_release(spec.id).is_none())
        .map(|spec| spec.id)
        .collect();
    assert!(missing.is_empty(), "not in the catalog: {missing:?}");
    Ok(())
}

/// Registers every `<id>.zip` in `CRESO_ADDON_DIR` and returns the grammar keys it loaded.
///
/// The directory may hold all language archives (`scripts/package-language-addons.py` without
/// `--language`, which also writes `catalog.json`; then every archive must be there) or only the
/// one a release builds (`.github/workflows/extension-release.yml`).
fn load_release_archives() -> Result<Vec<&'static str>, Box<dyn std::error::Error>> {
    let directory = env::var_os("CRESO_ADDON_DIR")
        .map(PathBuf::from)
        .ok_or_else(|| io::Error::other("Set CRESO_ADDON_DIR to the release output directory"))?;
    let full_build = directory.join("catalog.json").is_file();
    let mut keys = Vec::new();
    let extra = creso_core::language_addons::Pack::discover(&directory)?;
    for spec in ADDONS.iter().chain(extra.iter().map(|pack| pack.spec())) {
        let version = load_package_lazy(spec, &directory)
            .map_err(|err| io::Error::other(format!("{}: {err}", spec.id)))?;
        if version.is_some() {
            keys.extend_from_slice(spec.keys);
        } else if full_build {
            return Err(format!("Missing {}.zip", spec.id).into());
        }
    }
    if keys.is_empty() {
        return Err(format!("no <id>.zip language archive in {}", directory.display()).into());
    }
    Ok(keys)
}

#[test]
#[ignore = "requires the generated release archives in CRESO_ADDON_DIR"]
fn release_archives_lazy_startup_skips_wasm_compile() -> Result<(), Box<dyn std::error::Error>> {
    load_release_archives()?;
    Ok(())
}

#[test]
#[ignore = "requires the generated release archives in CRESO_ADDON_DIR"]
fn release_archives_load_and_highlight() -> Result<(), Box<dyn std::error::Error>> {
    let loaded = load_release_archives()?;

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
        ("blood", "fn greet() { html\"hello\" }\n"),
        ("gleam", "pub fn square(n: Int) -> Int { n * n }\n"),
        ("dockerfile", "FROM alpine:3\nRUN echo hello\n"),
        (
            "hcl",
            "resource \"example\" \"main\" {\n  enabled = true\n}\n",
        ),
        ("make", "all: build\n\t@echo hello\n"),
        (
            "less",
            "@primary: #333;\n.card { .bordered(2px); color: @primary; }\n",
        ),
        (
            "scss",
            "$primary: #333;\n@mixin card($c) { color: $c; }\n.card { @include card($primary); }\n",
        ),
        (
            "cmake",
            "cmake_minimum_required(VERSION 3.20)\nproject(MyApp LANGUAGES C)\n",
        ),
    ]
    .into_iter()
    .filter(|(key, _)| loaded.contains(key))
    {
        let mut highlighter = SyntaxHighlighter::new(key);
        assert_eq!(highlighter.language().as_ref(), key);
        assert!(highlighter.update(None, &source.into(), None), "{key}");
        if key == "blood" {
            let tree = highlighter.tree().ok_or("missing Blood tree")?;
            assert!(tree.root_node().to_sexp().contains("(tagged_string"));
        }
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

    // Validate optional tags before signing even when the editor has no sample for a language.
    let directory =
        PathBuf::from(env::var_os("CRESO_ADDON_DIR").ok_or("missing archive directory")?);
    for pack in creso_core::language_addons::Pack::discover(&directory)? {
        let package =
            super::LanguageAddon::load(pack.spec(), &directory)?.ok_or("missing package")?;
        for grammar in package.grammars {
            super::compile_grammar(&grammar)?;
        }
    }

    // Every loaded grammar compiles and parses, also those without a sample above.
    for key in loaded {
        let mut highlighter = SyntaxHighlighter::new(key);
        assert_eq!(highlighter.language().as_ref(), key);
        assert!(highlighter.update(None, &"\n".into(), None), "{key}");
        assert!(highlighter.tree().is_some(), "{key}");
    }
    Ok(())
}

#[test]
#[ignore = "requires the generated release archives in CRESO_ADDON_DIR"]
fn release_archives_blood_icon_renders() -> Result<(), Box<dyn std::error::Error>> {
    let dir = PathBuf::from(env::var_os("CRESO_ADDON_DIR").ok_or("missing archive directory")?);
    let spec = super::AddonSpec::for_language(creso_core::LanguageId::Blood)
        .ok_or("missing Blood spec")?;
    let Some(metadata) = super::LanguageAddon::load_metadata(spec, &dir)? else {
        return Ok(());
    };
    let mut icons = super::LanguageIcons::default();
    assert!(icons.set(spec.id, &metadata.icons));
    for light in [false, true] {
        let icon = icons.resolve(spec.id, light).ok_or("missing Blood icon")?;
        let renderer = creso_kit::SvgRenderer::new(std::sync::Arc::new(()));
        let image = icon.to_image_data(renderer)?;
        let bytes = image.as_bytes(0).ok_or("empty Blood icon")?;
        // The renderer returns BGRA. An opaque background alone must not pass.
        assert!(
            bytes
                .as_chunks::<4>()
                .0
                .iter()
                .any(|pixel| matches!(pixel, [_, green, red, 255] if red > green))
        );
        assert!(image.size(0).width.0 <= 128);
    }
    Ok(())
}

/// The Bash grammar lost its way at the first `function … end` block of a fish file (#673).
#[test]
#[ignore = "requires the generated release archives in CRESO_ADDON_DIR"]
fn release_archives_highlight_a_whole_fish_config() -> Result<(), Box<dyn std::error::Error>> {
    if !load_release_archives()?.contains(&"fish") {
        return Ok(());
    }
    let source = include_str!("fixtures/config.fish");
    let mut highlighter = SyntaxHighlighter::new("fish");
    assert!(highlighter.update(None, &source.into(), None));
    let tree = highlighter.tree().ok_or("no syntax tree")?;
    assert!(
        !tree.root_node().has_error(),
        "{}",
        tree.root_node().to_sexp()
    );

    let mut start = 0;
    for (index, line) in source.split_inclusive('\n').enumerate() {
        let range = start..start + line.trim_end().len();
        start += line.len();
        if range.is_empty() {
            continue;
        }
        assert!(
            highlighter
                .styles(&range, &TestColors)
                .iter()
                .any(|(_, style)| style.color.is_some()),
            "line {} has no colors: {line}",
            index + 1
        );
    }
    Ok(())
}

#[test]
fn fish_code_fences_do_not_use_the_bash_grammar() {
    assert!(!super::aliases("bash").contains(&"fish"));
    assert!(ADDONS.iter().any(|spec| spec.keys == ["fish"]));
}

#[test]
#[ignore = "requires the generated release archives in CRESO_ADDON_DIR"]
fn wasm_grammar_recovers_after_timed_out_parse() -> Result<(), Box<dyn std::error::Error>> {
    let loaded = load_release_archives()?;
    if loaded.contains(&"xml") {
        xml_recovers_after_timed_out_parse()?;
    }
    if loaded.contains(&"html") {
        html_recovers_after_timed_out_parse();
    }
    if loaded.contains(&"markdown") {
        markdown_recovers_after_timed_out_parse();
    }
    Ok(())
}

fn xml_recovers_after_timed_out_parse() -> Result<(), Box<dyn std::error::Error>> {
    let mut xml = String::from("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<xliff>\n");
    for index in 0..400 {
        let _ = writeln!(
            xml,
            "  <!-- note {index} -->\n  <trans-unit id=\"k{index}\"><source><![CDATA[Text {index}]]></source></trans-unit>"
        );
    }
    xml.push_str("</xliff>\n");

    let mut saw_xml_timeout = false;
    for us in [0u64, 50, 200, 500] {
        let mut highlighter = SyntaxHighlighter::new("xml");
        assert!(highlighter.update(None, &xml.clone().into(), None));

        // Delete across tags (unbalanced selection) with a tight timeout.
        let del_start = xml.find("id=\"k5\"").ok_or("missing start")?;
        let del_end = xml.find("<source><![CDATA[Text 300").ok_or("missing end")?;
        let mut after_first = xml.clone();
        after_first.replace_range(del_start..del_end, "");
        if !highlighter.update(None, &after_first.into(), Some(Duration::from_micros(us))) {
            saw_xml_timeout = true;
            let recovered = "<?xml version=\"1.0\"?><xliff/>";
            assert!(highlighter.update(None, &recovered.into(), None));
            let mut fresh = SyntaxHighlighter::new("xml");
            assert!(fresh.update(None, &recovered.into(), None));
            assert_eq!(
                highlighter.tree().map(|tree| tree.root_node().to_sexp()),
                fresh.tree().map(|tree| tree.root_node().to_sexp()),
            );
        }
    }
    assert!(
        saw_xml_timeout,
        "expected XML parse to time out at least once"
    );
    Ok(())
}

fn html_recovers_after_timed_out_parse() {
    let mut html = String::from("<div>\n");
    for index in 0..400 {
        let _ = writeln!(html, "  <section><p>Item {index}</p></section>");
    }
    html.push_str("</div>\n");
    let mut highlighter = SyntaxHighlighter::new("html");
    assert!(!highlighter.update(None, &html.into(), Some(Duration::ZERO)));
    assert!(highlighter.update(None, &"<div>ok</div>".into(), None));
}

fn markdown_recovers_after_timed_out_parse() {
    let mut markdown = String::new();
    for index in 0..400 {
        let _ = writeln!(markdown, "# Heading {index}\n\n- item *a* and **b**\n");
    }
    let mut highlighter = SyntaxHighlighter::new("markdown");
    assert!(!highlighter.update(None, &markdown.into(), Some(Duration::ZERO)));
    assert!(highlighter.update(None, &"# ok\n".into(), None));
}
