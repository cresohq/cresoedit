use std::error::Error;
use std::path::{Path, PathBuf};

use creso_core::LanguageId;

use super::super::extract::extract_file_symbols;
use super::{FileSymbols, SymbolPacker};

fn packed(path: &Path, relative_path: &str, source: &str) -> Option<FileSymbols> {
    let language = LanguageId::from_path(path);
    SymbolPacker::default().pack_source(Path::new("/p"), path, relative_path, language, source)
}

#[test]
fn unpacked_symbols_equal_the_extracted_ones() -> Result<(), Box<dyn Error>> {
    let long_line = format!(
        "fn first(text: &str) {{ let _ = \"{}\"; }}",
        "ü".repeat(200)
    );
    let name_after_the_cut = format!("pub(in {}) fn late() {{}}", "a::".repeat(60));
    let cases = [
        ("long.rs", long_line),
        ("late.rs", name_after_the_cut),
        (
            "impls.rs",
            String::from("impl A {\n fn a() {}\n fn b() {}\n}\nimpl B {\n fn a() {}\n}\nfn a() {}"),
        ),
        (
            "Shop.php",
            String::from(
                "<?php\nnamespace App;\nclass Shop {\n function open() {}\n const A = 1;\n}\n",
            ),
        ),
    ];
    // One packer for all files, as in the walk: nothing of a file may reach the next one.
    let mut packer = SymbolPacker::default();
    for (name, source) in &cases {
        let path = Path::new("/p/src").join(name);
        let relative_path = format!("src/{name}");
        let language = LanguageId::from_path(&path);
        let file = packer
            .pack_source(Path::new("/p"), &path, &relative_path, language, source)
            .ok_or("no symbols")?;
        let unpacked: Vec<_> = file.iter().map(|sym| sym.to_def(Path::new("/p"))).collect();
        assert_eq!(
            unpacked,
            extract_file_symbols(&path, &relative_path, language, source),
            "{name}"
        );
    }
    Ok(())
}

#[test]
fn a_file_without_symbols_is_not_stored() {
    assert!(packed(Path::new("/p/a.rs"), "a.rs", "// nothing\n").is_none());
}

#[test]
fn paths_that_the_relative_path_does_not_give_back_are_kept() -> Result<(), Box<dyn Error>> {
    let regular = Path::new("/p").join("src").join("a.rs");
    for (path, relative_path, is_irregular) in [
        (regular.as_path(), "src/a.rs", false),
        (Path::new("/p/src/a\\b.rs"), "src/a/b.rs", true),
        (Path::new("/p/bad\u{fffd}.rs"), "bad.rs", true),
        (Path::new("/elsewhere/a.rs"), "/elsewhere/a.rs", true),
    ] {
        let file = packed(path, relative_path, "fn a() {}").ok_or("no symbols")?;
        let mut written = PathBuf::from("/left/over");
        file.write_path(Path::new("/p"), &mut written);
        assert_eq!(written, path);
        assert_eq!(
            file.irregular_path.is_some(),
            is_irregular,
            "{}",
            path.display()
        );
    }
    Ok(())
}
