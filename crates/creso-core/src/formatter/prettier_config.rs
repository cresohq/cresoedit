//! Prettier configuration that runs code from the project when Prettier loads it.
//!
//! Prettier executes JavaScript and TypeScript config files (`prettier.config.js`,
//! `.prettierrc.mjs`, …), loads the plugins a config lists, and loads a shared config module
//! when a config is only a package name (`"prettier": "@company/prettier-config"`). Any
//! Prettier, also the one installed on the computer, does this for a file it formats. Such a
//! config therefore needs the same per-project permission as a project's own Prettier binary.
//!
//! The checks err on the side of asking: a config that cannot be read or classified counts as
//! running code. These touch the filesystem and run inside the background format job.

use std::fs;
use std::path::{Path, PathBuf};

use super::project_lookup::{
    PRETTIER_CONFIGS, any_file, binary_search_dirs_below, package_json_has_prettier,
};

#[cfg(test)]
mod tests;

/// Extensions of config files that Prettier runs as JavaScript or TypeScript.
const SCRIPT_EXTENSIONS: [&str; 6] = ["js", "cjs", "mjs", "ts", "cts", "mts"];

/// A Prettier config of the project that runs code when Prettier loads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ExecutableConfig {
    /// The config file.
    pub(super) file: PathBuf,
    /// The folder the user's choice is stored for: the project root for files in the project,
    /// else the folder that holds the config.
    pub(super) scope: PathBuf,
}

/// A Prettier config that runs code and that Prettier may load for a file in `directory`.
///
/// Every folder that may hold a project's own formatter (see
/// [`super::project_lookup::binary_search_dirs`]) counts, also behind a nearer config that only
/// sets options. When none of them has a Prettier config at all, Prettier keeps looking upward,
/// also above the project, and the nearest config there counts too.
pub(super) fn find_executable_prettier_config(
    directory: Option<&Path>,
    project_root: Option<&Path>,
) -> Option<ExecutableConfig> {
    find_executable_prettier_config_below(directory, project_root, dirs::home_dir().as_deref())
}

/// [`find_executable_prettier_config`] with the home directory given.
///
/// The scope is canonical, so a project opened through a symlink shares the stored choice.
pub(super) fn find_executable_prettier_config_below(
    directory: Option<&Path>,
    project_root: Option<&Path>,
    home: Option<&Path>,
) -> Option<ExecutableConfig> {
    let in_project = project_root.filter(|root| directory.is_some_and(|dir| dir.starts_with(root)));
    let found = |dir: &Path, file: PathBuf| {
        let scope = in_project.unwrap_or(dir);
        ExecutableConfig {
            file,
            scope: fs::canonicalize(scope).unwrap_or_else(|_| scope.to_path_buf()),
        }
    };
    let mut last = None;
    let mut configured = false;
    for dir in binary_search_dirs_below(directory, project_root, home) {
        if let Some(file) = executable_config_in(dir) {
            return Some(found(dir, file));
        }
        configured = configured || has_config(dir);
        last = Some(dir);
    }
    if configured {
        // Prettier stops at the nearest folder with a config.
        return None;
    }
    let nearest = last?.parent()?.ancestors().find(|dir| has_config(dir))?;
    executable_config_in(nearest).map(|file| found(nearest, file))
}

/// Whether `dir` holds any Prettier config, so Prettier stops looking further up.
fn has_config(dir: &Path) -> bool {
    any_file(dir, &PRETTIER_CONFIGS)
        || package_json_has_prettier(dir)
        || package_yaml_runs_code(&dir.join("package.yaml"))
}

/// The first Prettier config in `dir` that runs code.
///
/// Every config of the folder counts, not only the one Prettier would pick.
fn executable_config_in(dir: &Path) -> Option<PathBuf> {
    let config = PRETTIER_CONFIGS.iter().find_map(|name| {
        let path = dir.join(name);
        (path.is_file() && config_file_runs_code(&path)).then_some(path)
    });
    config.or_else(|| {
        let manifest = dir.join("package.json");
        let yaml_manifest = dir.join("package.yaml");
        if package_json_runs_code(&manifest) {
            Some(manifest)
        } else if package_yaml_runs_code(&yaml_manifest) {
            Some(yaml_manifest)
        } else {
            None
        }
    })
}

/// Whether the config file at `path` runs code: a script, or a data file that lists plugins or
/// names a shared config module.
fn config_file_runs_code(path: &Path) -> bool {
    let extension = path.extension().and_then(|ext| ext.to_str()).unwrap_or("");
    if SCRIPT_EXTENSIONS.contains(&extension) {
        return true;
    }
    let Ok(text) = fs::read_to_string(path) else {
        return true;
    };
    data_config_runs_code(&text, extension)
}

/// Whether a JSON, JSON5, YAML, or TOML config (`extension` empty for `.prettierrc`, which is
/// JSON or YAML) lists plugins or is a shared config name instead of a set of options.
///
/// Escapes (`"\u0070lugins"`) and YAML tags (`!!binary`) could spell a key without its letters,
/// so any backslash or `!!` counts as running code.
pub(super) fn data_config_runs_code(text: &str, extension: &str) -> bool {
    if text.contains("plugin") || text.contains('\\') || text.contains("!!") {
        return true;
    }
    // A TOML document is always a table of options.
    extension != "toml" && !starts_with_mapping(text)
}

/// Whether a JSON or YAML document is a mapping, judged by its first line with content.
///
/// Anything else (a string naming a shared config, a list, a syntax this check does not know)
/// returns `false`.
fn starts_with_mapping(text: &str) -> bool {
    let first = text
        .lines()
        .map(str::trim)
        .map(|line| line.strip_prefix("---").map_or(line, str::trim))
        .find(|line| !line.is_empty() && !line.starts_with('#') && !line.starts_with("//"));
    let Some(line) = first else {
        // An empty config holds no options and loads nothing.
        return true;
    };
    if line.starts_with('{') {
        return true;
    }
    if let Some(quote) = line.chars().next().filter(|c| matches!(c, '"' | '\'')) {
        // A quoted key: `"semi": false`. A lone quoted string names a shared config.
        return line
            .get(1..)
            .and_then(|rest| rest.split_once(quote))
            .is_some_and(|(_, after)| after.trim_start().starts_with(':'));
    }
    // A plain YAML key: `semi: false` or `overrides:`. A plain scalar cannot contain `: `, but a
    // comment can: `prettier-config-evil #: x` is the string `prettier-config-evil`.
    let line = [" #", "\t#"]
        .iter()
        .filter_map(|comment| line.find(comment))
        .min()
        .and_then(|end| line.get(..end))
        .unwrap_or(line)
        .trim_end();
    let plain_key = line
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_');
    plain_key && (line.contains(": ") || line.ends_with(':'))
}

/// Whether `package.json` has a `prettier` entry that names a shared config or lists plugins.
fn package_json_runs_code(path: &Path) -> bool {
    let Ok(text) = fs::read_to_string(path) else {
        return false;
    };
    let Ok(manifest) = serde_json::from_str::<serde_json::Value>(&text) else {
        // Prettier cannot read a broken `package.json` either.
        return false;
    };
    match manifest.get("prettier") {
        None => false,
        Some(options @ serde_json::Value::Object(_)) => options.to_string().contains("plugin"),
        Some(_) => true,
    }
}

/// Whether `package.yaml` may hold a Prettier config. Without a YAML parser, any mention counts,
/// and so does an escape that could spell one.
fn package_yaml_runs_code(path: &Path) -> bool {
    fs::read_to_string(path).is_ok_and(|text| text.contains("prettier") || text.contains('\\'))
}
