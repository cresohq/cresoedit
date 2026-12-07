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
fn release_archives_lazy_startup_skips_wasm_compile() -> Result<(), Box<dyn std::error::Error>> {
    let directory = env::var_os("CRESO_ADDON_DIR")
        .map(PathBuf::from)
        .ok_or_else(|| io::Error::other("Set CRESO_ADDON_DIR to the release output directory"))?;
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
        .ok_or_else(|| io::Error::other("Set CRESO_ADDON_DIR to the release output directory"))?;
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
