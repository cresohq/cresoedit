use std::collections::BTreeMap;
use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};

use creso_core::LanguageId;
use proptest::prelude::*;
use tempfile::tempdir;

use super::super::packed::{FileSymbols, SymbolPacker, testing::pack};
use super::super::{MAX_INDEXED_FILES, SymbolIndex, SymbolIndexChanges};

/// Indexed file paths relative to `root`, sorted, with forward slashes.
fn indexed_paths(index: &SymbolIndex, root: &Path) -> Vec<String> {
    let mut paths: Vec<String> = index
        .files
        .iter()
        .flatten()
        .map(|file| {
            let mut path = PathBuf::new();
            file.write_path(root, &mut path);
            assert!(path.is_file(), "{}", path.display());
            file.relative_path().to_owned()
        })
        .collect();
    paths.sort();
    paths
}

fn names(index: &SymbolIndex, name: &str) -> Vec<PathBuf> {
    index
        .symbols_by_name(name)
        .map(|sym| sym.to_def(&index.root).path.to_path_buf())
        .collect()
}

#[test]
fn directory_rename_drops_old_files_and_indexes_new_ones() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let root = dir.path();
    fs::create_dir_all(root.join("old/sub"))?;
    fs::write(root.join("old/a.rs"), "pub fn alpha_fn() {}\n")?;
    fs::write(root.join("old/sub/b.rs"), "pub struct BetaData;\n")?;
    fs::write(root.join("keep.rs"), "pub fn keep_fn() {}\n")?;

    let mut index = SymbolIndex::build_for_project(root, true);
    assert_eq!(
        indexed_paths(&index, root),
        ["keep.rs", "old/a.rs", "old/sub/b.rs"]
    );

    fs::rename(root.join("old"), root.join("new"))?;
    index.update_files(&[root.join("old"), root.join("new")]);

    assert_eq!(
        indexed_paths(&index, root),
        ["keep.rs", "new/a.rs", "new/sub/b.rs"]
    );
    assert_eq!(names(&index, "alpha_fn"), [root.join("new/a.rs")]);
    assert_eq!(names(&index, "BetaData"), [root.join("new/sub/b.rs")]);
    assert_eq!(index.total_symbols(), 3);
    Ok(())
}

#[test]
fn directory_delete_drops_every_file_below_it() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let root = dir.path();
    fs::create_dir_all(root.join("gone/deep"))?;
    fs::write(root.join("gone/a.rs"), "pub fn gone_a() {}\n")?;
    fs::write(root.join("gone/deep/b.rs"), "pub fn gone_b() {}\n")?;
    // A sibling sharing the name prefix must survive.
    fs::write(root.join("gone_sibling.rs"), "pub fn sibling_fn() {}\n")?;

    let mut index = SymbolIndex::build_for_project(root, true);
    fs::remove_dir_all(root.join("gone"))?;
    index.update_files(&[root.join("gone")]);

    assert_eq!(indexed_paths(&index, root), ["gone_sibling.rs"]);
    assert_eq!(names(&index, "gone_a"), Vec::<PathBuf>::new());
    assert_eq!(names(&index, "gone_b"), Vec::<PathBuf>::new());
    Ok(())
}

#[test]
fn incremental_updates_apply_gitignore_rules_like_the_full_build() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let root = dir.path();
    fs::create_dir_all(root.join(".git"))?;
    fs::write(root.join(".gitignore"), "generated/\n*.gen.rs\n")?;
    fs::create_dir_all(root.join("src"))?;
    fs::write(root.join("src/.gitignore"), "local.rs\n")?;
    fs::write(root.join("src/main.rs"), "fn main() {}\n")?;

    let mut index = SymbolIndex::build_for_project(root, true);
    assert_eq!(indexed_paths(&index, root), ["src/main.rs"]);

    fs::create_dir_all(root.join("generated/deep"))?;
    fs::write(root.join("generated/deep/x.rs"), "pub fn gen_x() {}\n")?;
    fs::write(root.join("src/out.gen.rs"), "pub fn gen_out() {}\n")?;
    fs::write(root.join("src/local.rs"), "pub fn local_fn() {}\n")?;
    fs::write(root.join("src/lib.rs"), "pub fn lib_fn() {}\n")?;
    index.update_files(&[
        root.join("generated/deep/x.rs"),
        root.join("generated"),
        root.join("src/out.gen.rs"),
        root.join("src/local.rs"),
        root.join("src/lib.rs"),
    ]);

    assert_eq!(indexed_paths(&index, root), ["src/lib.rs", "src/main.rs"]);
    assert_eq!(
        indexed_paths(&SymbolIndex::build_for_project(root, true), root),
        indexed_paths(&index, root)
    );
    Ok(())
}

#[test]
fn incremental_updates_respect_the_file_limit() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let root = dir.path();
    let mut index = SymbolIndex::build_for_project(root, true);
    index.add_files(
        (0..MAX_INDEXED_FILES).map(|n| pack(root, &root.join(format!("virtual/{n}.rs")), &[])),
    );
    fs::write(root.join("extra.rs"), "pub fn extra_fn() {}\n")?;
    index.update_files(&[root.join("extra.rs")]);

    assert_eq!(index.files.iter().flatten().count(), MAX_INDEXED_FILES);
    assert_eq!(names(&index, "extra_fn"), Vec::<PathBuf>::new());
    Ok(())
}

#[test]
fn changes_scanned_for_another_root_are_ignored() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let root = dir.path();
    fs::write(root.join("a.rs"), "pub fn a_fn() {}\n")?;
    let mut index = SymbolIndex::build_for_project(root, true);
    let changes = index.scan_changes(&[root.join("a.rs")]);
    index = SymbolIndex::default();
    index.apply_changes(changes);

    assert_eq!(index.total_symbols(), 0);
    let unrooted = SymbolIndex::default().scan_changes(&[root.join("a.rs")]);
    assert_eq!(unrooted.files.len(), 0);
    Ok(())
}

#[test]
fn ignored_files_are_indexed_only_when_showing_ignored_files() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let root = dir.path();
    fs::write(root.join(".ignore"), "hidden.rs\n")?;
    fs::write(root.join(".gitignore"), "generated/\n")?;
    fs::create_dir(root.join("generated"))?;
    fs::write(root.join("a.rs"), "pub fn alpha_fn() {}\n")?;
    fs::write(root.join("hidden.rs"), "pub fn hidden_fn() {}\n")?;
    fs::write(root.join("generated/g.rs"), "pub fn gen_fn() {}\n")?;

    assert_eq!(
        indexed_paths(&SymbolIndex::build_for_project(root, true), root),
        ["a.rs"]
    );
    let mut index = SymbolIndex::build_for_project(root, false);
    assert_eq!(
        indexed_paths(&index, root),
        ["a.rs", "generated/g.rs", "hidden.rs"]
    );

    // Incremental updates keep the rules the index was built with.
    fs::write(root.join("hidden.rs"), "pub fn hidden_two() {}\n")?;
    index.update_files(&[root.join("hidden.rs")]);
    assert_eq!(names(&index, "hidden_two"), [root.join("hidden.rs")]);
    Ok(())
}

/// A folder and a few files below it, so that a change can hit one file or all of them.
const PATHS: [&str; 5] = ["a.rs", "b.rs", "dir/a.rs", "dir/b.rs", "dir/deep/c.rs"];

fn pack_functions(root: &Path, file: &str, names: &[String]) -> Option<FileSymbols> {
    let source = names.iter().fold(String::new(), |source, name| {
        source + "fn " + name + "() {}\n"
    });
    let path = root.join(file);
    SymbolPacker::default().pack_source(root, &path, file, LanguageId::Rust, &source)
}

proptest! {
    /// After any changes, the index answers like one built from the final files, and it holds
    /// nothing of what was removed.
    #[test]
    fn updates_give_the_same_index_as_a_new_build(
        steps in proptest::collection::vec(
            (
                0..PATHS.len(),
                any::<bool>(),
                proptest::collection::vec("[a-bA-B_]{1,3}", 0..6),
            ),
            1..12,
        ),
    ) {
        let root = Path::new("/project");
        let empty = SymbolIndex { root: root.to_path_buf(), ..SymbolIndex::default() };
        let mut updated = empty.clone();
        let mut on_disk: BTreeMap<&str, Vec<String>> = BTreeMap::new();
        for (file, whole_folder, names) in &steps {
            let file = PATHS.get(*file).copied().unwrap_or_default();
            let changed = match file.split_once('/') {
                Some((folder, _)) if *whole_folder => {
                    on_disk.retain(|other, _| !other.starts_with("dir/"));
                    folder
                }
                _ => file,
            };
            on_disk.insert(file, names.clone());
            updated.apply_changes(SymbolIndexChanges {
                root: root.to_path_buf(),
                removed_roots: vec![root.join(changed)],
                files: pack_functions(root, file, names).into_iter().collect(),
                composer: None,
            });
        }
        let mut rebuilt = empty;
        rebuilt.add_files(
            on_disk.iter().filter_map(|(file, names)| pack_functions(root, file, names)),
        );

        for query in ["", "a", "B", "ab", "_"] {
            prop_assert_eq!(
                updated.search_symbols(query, usize::MAX),
                rebuilt.search_symbols(query, usize::MAX)
            );
            prop_assert_eq!(
                updated.complete_symbols(query, LanguageId::Rust, usize::MAX),
                rebuilt.complete_symbols(query, LanguageId::Rust, usize::MAX)
            );
            prop_assert_eq!(
                updated.symbols_by_name(query).count(),
                on_disk.values().flatten().filter(|name| *name == query).count()
            );
        }
        prop_assert_eq!(updated.names.len(), rebuilt.total_symbols());
        prop_assert_eq!(updated.names.capacity(), updated.names.len());
        prop_assert!(updated.files.len() <= PATHS.len());
    }
}
