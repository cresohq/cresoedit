use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};

use tempfile::tempdir;

use super::super::{MAX_INDEXED_FILES, SymbolIndex};

/// Indexed file paths relative to `root`, sorted, with forward slashes.
fn indexed_paths(index: &SymbolIndex, root: &Path) -> Vec<String> {
    let mut paths: Vec<String> = index
        .file_ids
        .keys()
        .filter_map(|path| path.strip_prefix(root).ok())
        .map(|rel| rel.to_string_lossy().replace('\\', "/"))
        .collect();
    paths.sort();
    paths
}

fn names(index: &SymbolIndex, name: &str) -> Vec<PathBuf> {
    index
        .symbols_by_name(name)
        .map(|sym| sym.path.to_path_buf())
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
    for n in 0..MAX_INDEXED_FILES {
        index.insert_file_symbols(root.join(format!("virtual/{n}.rs")), Vec::new());
    }
    fs::write(root.join("extra.rs"), "pub fn extra_fn() {}\n")?;
    index.update_files(&[root.join("extra.rs")]);

    assert_eq!(index.file_ids.len(), MAX_INDEXED_FILES);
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
