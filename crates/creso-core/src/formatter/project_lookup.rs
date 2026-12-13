//! Project lookups for web formatters: Biome vs. Prettier config and a local Prettier install.
//!
//! These touch the filesystem and run inside the background format job.

use std::fs;
use std::path::{Path, PathBuf};

/// The formatter a project uses for JavaScript, TypeScript, and JSON.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum JsFormatter {
    Biome,
    Prettier,
}

const BIOME_CONFIGS: [&str; 2] = ["biome.json", "biome.jsonc"];

pub(super) const PRETTIER_CONFIGS: [&str; 18] = [
    ".prettierrc",
    ".prettierrc.json",
    ".prettierrc.json5",
    ".prettierrc.yaml",
    ".prettierrc.yml",
    ".prettierrc.toml",
    ".prettierrc.js",
    ".prettierrc.cjs",
    ".prettierrc.mjs",
    ".prettierrc.ts",
    ".prettierrc.cts",
    ".prettierrc.mts",
    "prettier.config.js",
    "prettier.config.cjs",
    "prettier.config.mjs",
    "prettier.config.ts",
    "prettier.config.cts",
    "prettier.config.mts",
];

const LOCAL_PRETTIER: &str = "node_modules/.bin/prettier";

/// A formatter binary that belongs to a project (`node_modules/.bin/prettier`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct LocalTool {
    /// The executable.
    pub(super) binary: PathBuf,
    /// The folder the user's choice about running it is stored for: the project root for files
    /// in the project, else the folder that holds `node_modules`.
    pub(super) scope: PathBuf,
}

/// Directories from `directory` upward that config lookups search, ending at `project_root`
/// when `directory` lies in it.
///
/// Files outside the project search all their ancestors: a config only picks the tool.
pub(super) fn search_dirs<'a>(
    directory: Option<&'a Path>,
    project_root: Option<&'a Path>,
) -> impl Iterator<Item = &'a Path> {
    let stop = project_root.filter(|root| directory.is_some_and(|dir| dir.starts_with(root)));
    dirs_up_to(directory, stop)
}

/// Directories from `directory` upward that may hold a project's own formatter binary.
///
/// Inside the project the search ends at `project_root`. A file outside the project searches up
/// to its Git root or the home directory, whichever comes first, and only its own folder when it
/// has neither: a `node_modules` in a shared parent such as `/tmp` is never picked up.
pub(super) fn binary_search_dirs<'a>(
    directory: Option<&'a Path>,
    project_root: Option<&'a Path>,
) -> impl Iterator<Item = &'a Path> {
    binary_search_dirs_below(directory, project_root, dirs::home_dir().as_deref())
}

/// [`binary_search_dirs`] with the home directory given.
pub(super) fn binary_search_dirs_below<'a>(
    directory: Option<&'a Path>,
    project_root: Option<&'a Path>,
    home: Option<&Path>,
) -> impl Iterator<Item = &'a Path> + use<'a> {
    let stop = directory.map(|dir| match project_root {
        Some(root) if dir.starts_with(root) => root,
        _ => dir
            .ancestors()
            .find(|ancestor| Some(*ancestor) == home || is_git_root(ancestor))
            .unwrap_or(dir),
    });
    dirs_up_to(directory, stop)
}

/// `directory` and its ancestors up to and including `stop` (all of them without a stop).
fn dirs_up_to<'a>(
    directory: Option<&'a Path>,
    stop: Option<&'a Path>,
) -> impl Iterator<Item = &'a Path> {
    directory
        .into_iter()
        .flat_map(Path::ancestors)
        .scan(false, move |done, dir| {
            if *done {
                return None;
            }
            *done = Some(dir) == stop;
            Some(dir)
        })
}

/// Whether `dir` holds a Git repository: a `.git` file (worktree or submodule) or a `.git`
/// folder with a `HEAD`. A stray empty `.git` folder (for example in `/tmp`) does not count.
fn is_git_root(dir: &Path) -> bool {
    let dot_git = dir.join(".git");
    dot_git.is_file() || dot_git.join("HEAD").is_file()
}

/// Picks Biome or Prettier from the nearest config file; Biome when neither is configured.
///
/// A directory with both configs counts as Biome.
pub(super) fn js_formatter(directory: Option<&Path>, project_root: Option<&Path>) -> JsFormatter {
    search_dirs(directory, project_root)
        .find_map(|dir| {
            if any_file(dir, &BIOME_CONFIGS) {
                Some(JsFormatter::Biome)
            } else if any_file(dir, &PRETTIER_CONFIGS) || package_json_has_prettier(dir) {
                Some(JsFormatter::Prettier)
            } else {
                None
            }
        })
        .unwrap_or(JsFormatter::Biome)
}

/// The nearest `node_modules/.bin/prettier` in [`binary_search_dirs`].
///
/// The scope is canonical, so a project opened through a symlink shares the stored choice.
pub(super) fn find_local_prettier(
    directory: Option<&Path>,
    project_root: Option<&Path>,
) -> Option<LocalTool> {
    let in_project = project_root.filter(|root| directory.is_some_and(|dir| dir.starts_with(root)));
    binary_search_dirs(directory, project_root).find_map(|dir| {
        let binary = dir.join(LOCAL_PRETTIER);
        if !binary.is_file() {
            return None;
        }
        let scope = in_project.unwrap_or(dir);
        Some(LocalTool {
            binary,
            scope: fs::canonicalize(scope).unwrap_or_else(|_| scope.to_path_buf()),
        })
    })
}

pub(super) fn any_file(dir: &Path, names: &[&str]) -> bool {
    names.iter().any(|name| dir.join(name).is_file())
}

pub(super) fn package_json_has_prettier(dir: &Path) -> bool {
    fs::read_to_string(dir.join("package.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .is_some_and(|manifest| manifest.get("prettier").is_some())
}
