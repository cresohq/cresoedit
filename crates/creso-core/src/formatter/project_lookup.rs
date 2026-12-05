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

const PRETTIER_CONFIGS: [&str; 18] = [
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

#[cfg(not(windows))]
const LOCAL_PRETTIER: &str = "node_modules/.bin/prettier";
#[cfg(windows)]
const LOCAL_PRETTIER: &str = "node_modules/.bin/prettier.cmd";

/// Directories from `directory` upward, ending at `project_root` when `directory` lies in it.
///
/// Files outside the project search all their ancestors.
pub(super) fn search_dirs<'a>(
    directory: Option<&'a Path>,
    project_root: Option<&'a Path>,
) -> impl Iterator<Item = &'a Path> {
    let stop = project_root.filter(|root| directory.is_some_and(|dir| dir.starts_with(root)));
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

/// The nearest `node_modules/.bin/prettier` between `directory` and the project root.
pub(super) fn find_local_prettier(
    directory: Option<&Path>,
    project_root: Option<&Path>,
) -> Option<PathBuf> {
    search_dirs(directory, project_root)
        .map(|dir| dir.join(LOCAL_PRETTIER))
        .find(|candidate| candidate.is_file())
}

fn any_file(dir: &Path, names: &[&str]) -> bool {
    names.iter().any(|name| dir.join(name).is_file())
}

fn package_json_has_prettier(dir: &Path) -> bool {
    fs::read_to_string(dir.join("package.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .is_some_and(|manifest| manifest.get("prettier").is_some())
}
