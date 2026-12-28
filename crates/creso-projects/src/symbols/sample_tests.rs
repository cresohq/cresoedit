//! Results for a sample project of real source files, compared with `fixtures/expected.txt`.
//!
//! The expected results were recorded before the index stored its texts compactly (#720). After an
//! intended change of the results, record them again with `CRESO_UPDATE_SYMBOL_SAMPLE=1`.

use std::collections::HashSet;
use std::error::Error;
use std::fmt::Write;
use std::fs;
use std::path::Path;

use creso_core::LanguageId;
use tempfile::tempdir;

use super::SymbolIndex;

const SAMPLE: &str = include_str!("fixtures/sample.txt");
const EXPECTED: &str = include_str!("fixtures/expected.txt");

/// The files of the sample, which starts each one with a `=== <path>` line.
fn sample_files() -> impl Iterator<Item = (&'static str, &'static str)> {
    // JavaScript compares with `===` in the middle of a line.
    SAMPLE
        .trim_start_matches("=== ")
        .split("\n=== ")
        .filter_map(|section| section.split_once('\n'))
}

fn write_searches(index: &SymbolIndex, out: &mut String) -> Result<(), Box<dyn Error>> {
    let queries = [
        ("", 12),
        ("", usize::MAX),
        ("order", 50),
        (" ORDER ", 3),
        ("services\\", 50),
        ("a", 25),
        ("ü", 5),
        ("nothing_like_this", 5),
    ];
    for (query, limit) in queries {
        writeln!(out, "search {query:?} {limit}")?;
        for symbol in index.search_symbols(query, limit) {
            assert_eq!(*symbol.path, *index.root().join(&*symbol.relative_path));
            writeln!(
                out,
                "  {} {:?} {:?} {}:{}:{} {:?} {:?} `{}`",
                symbol.name,
                symbol.kind,
                symbol.language,
                symbol.relative_path,
                symbol.line,
                symbol.column,
                symbol.qualified_name,
                symbol.container,
                symbol.signature,
            )?;
        }
    }
    Ok(())
}

fn write_completions(index: &SymbolIndex, out: &mut String) -> Result<(), Box<dyn Error>> {
    for prefix in ["o", "Or", "c", "S", "st", "MAX_", "\u{212a}", "ü"] {
        for language in [
            LanguageId::Rust,
            LanguageId::Php,
            LanguageId::Tsx,
            LanguageId::Markdown,
        ] {
            writeln!(out, "complete {prefix:?} {language:?}")?;
            for hit in index.complete_symbols(prefix, language, 20) {
                assert_eq!(
                    index.symbol_completion(&hit.name, language).as_ref(),
                    Some(&hit)
                );
                writeln!(
                    out,
                    "  {} {:?} {} +{}",
                    hit.name, hit.kind, hit.relative_path, hit.other_definitions
                )?;
            }
        }
    }
    Ok(())
}

/// Go to Definition at the first use of each word of each file.
fn write_definitions(index: &SymbolIndex, out: &mut String) -> Result<(), Box<dyn Error>> {
    for (relative_path, source) in sample_files() {
        let path = index.root().join(relative_path);
        let language = LanguageId::from_path(&path);
        let mut seen = HashSet::new();
        writeln!(out, "definitions in {relative_path}")?;
        for word in source.split(|ch: char| !ch.is_ascii_alphanumeric() && ch != '_') {
            if word.is_empty() || !seen.insert(word) {
                continue;
            }
            let offset = word.as_ptr().addr() - source.as_ptr().addr();
            let Some((range, targets)) =
                index.resolve_definition(Some(&path), source, offset, language)
            else {
                continue;
            };
            write!(out, "  {offset} {:?}", source.get(range))?;
            for target in targets {
                assert_eq!(target.path, index.root().join(&target.relative_path));
                write!(
                    out,
                    " -> {}:{}:{} {} {:?} {} `{}`",
                    target.relative_path,
                    target.line,
                    target.column,
                    target.name,
                    target.kind,
                    target.score,
                    target.signature,
                )?;
            }
            writeln!(out)?;
        }
    }
    Ok(())
}

#[test]
fn a_real_sample_gives_the_recorded_results() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    for (relative_path, source) in sample_files() {
        let path = dir.path().join(relative_path);
        fs::create_dir_all(path.parent().ok_or("a file without a folder")?)?;
        fs::write(path, source)?;
    }
    let index = SymbolIndex::build_for_project(dir.path(), true);
    let mut found = String::new();
    write_searches(&index, &mut found)?;
    write_completions(&index, &mut found)?;
    write_definitions(&index, &mut found)?;

    if std::env::var_os("CRESO_UPDATE_SYMBOL_SAMPLE").is_some() {
        let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/symbols/fixtures/expected.txt");
        fs::write(file, &found)?;
        return Ok(());
    }
    for (number, (found, expected)) in found.lines().zip(EXPECTED.lines()).enumerate() {
        assert_eq!(found, expected, "line {}", number + 1);
    }
    assert_eq!(found.lines().count(), EXPECTED.lines().count());
    Ok(())
}
