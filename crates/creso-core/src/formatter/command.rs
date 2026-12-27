//! Choose the formatter executable, its arguments, and the file name it sees for stdin.

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use super::prettier_config::{ExecutableConfig, find_executable_prettier_config};
use super::project_lookup::{JsFormatter, LocalTool, find_local_prettier, js_formatter};
use super::{
    FormatError, LocalFormatterChoice, LocalFormatterChoices, ProjectCode, local_formatter_choice,
};
use crate::LanguageId;

/// The formatter used for `language` when the project does not pick another one.
pub(super) const fn default_tool(language: LanguageId) -> Option<&'static str> {
    Some(match language {
        LanguageId::Rust => "rustfmt",
        LanguageId::Go => "gofmt",
        LanguageId::Shell => "shfmt",
        LanguageId::Python => "ruff",
        LanguageId::C | LanguageId::Cpp => "clang-format",
        LanguageId::Css
        | LanguageId::Less
        | LanguageId::Scss
        | LanguageId::Html
        | LanguageId::Markdown
        | LanguageId::Yaml => "prettier",
        LanguageId::JavaScript
        | LanguageId::Jsx
        | LanguageId::TypeScript
        | LanguageId::Tsx
        | LanguageId::Json => "biome",
        _ => return None,
    })
}

/// Builds the formatter command for `language`.
///
/// `directory` is the folder the formatter runs in (the file's folder, else the project root).
/// Project lookups (Rust edition, Biome/Prettier config, local Prettier) walk up from there.
/// A local Prettier runs only when `local_tools` allows it (see [`program`]), and Prettier loads
/// a project config that runs code only then, too (see [`skips_config`]).
pub(super) fn formatter_command(
    language: LanguageId,
    path: Option<&Path>,
    directory: Option<&Path>,
    project_root: Option<&Path>,
    local_tools: &LocalFormatterChoices,
) -> Result<(&'static str, Command), FormatError> {
    let web_tool = || match js_formatter(directory, project_root) {
        JsFormatter::Biome => "biome",
        JsFormatter::Prettier => "prettier",
    };
    let (tool, default_name) = match language {
        LanguageId::Rust => ("rustfmt", "untitled.rs"),
        LanguageId::Go => ("gofmt", "untitled.go"),
        LanguageId::Shell => ("shfmt", "untitled.bash"),
        LanguageId::Python => ("ruff", "untitled.py"),
        LanguageId::C => ("clang-format", "untitled.c"),
        LanguageId::Cpp => ("clang-format", "untitled.cpp"),
        LanguageId::Css => ("prettier", "untitled.css"),
        LanguageId::Less => ("prettier", "untitled.less"),
        LanguageId::Scss => ("prettier", "untitled.scss"),
        LanguageId::Html => ("prettier", "untitled.html"),
        LanguageId::Markdown => ("prettier", "untitled.md"),
        LanguageId::Yaml => ("prettier", "untitled.yaml"),
        LanguageId::JavaScript => (web_tool(), "untitled.js"),
        LanguageId::Jsx => (web_tool(), "untitled.jsx"),
        LanguageId::TypeScript => (web_tool(), "untitled.ts"),
        LanguageId::Tsx => (web_tool(), "untitled.tsx"),
        LanguageId::Json => (web_tool(), "untitled.json"),
        _ => return Err(FormatError::Unsupported(language.display_name())),
    };
    if tool == "shfmt"
        && let Some(dialect) = path.and_then(unformatted_shell_dialect)
    {
        return Err(FormatError::Unsupported(dialect));
    }
    let filename = stdin_filename(language, tool, path, default_name);

    let local = match tool {
        "prettier" => find_local_prettier(directory, project_root),
        _ => None,
    };
    let mut command = Command::new(program(tool, local, local_tools)?);
    crate::child_env::sanitize(&mut command);
    crate::child_env::hide_console(&mut command);
    match tool {
        "rustfmt" => {
            command.args(["--emit", "stdout", "--edition", &rust_edition(directory)]);
        }
        "shfmt" => {
            command.arg("--filename").arg(&filename);
        }
        "ruff" => {
            command
                .args(["format", "--stdin-filename"])
                .arg(&filename)
                .arg("-");
        }
        "biome" => {
            command.args(["format", "--stdin-file-path"]).arg(&filename);
        }
        "prettier" => {
            let config = find_executable_prettier_config(directory, project_root);
            if skips_config(tool, config, local_tools)? {
                command.arg("--no-config");
            }
            command.arg("--stdin-filepath").arg(&filename);
        }
        "clang-format" => {
            let mut arg = std::ffi::OsString::from("--assume-filename=");
            arg.push(&filename);
            command.arg(arg);
        }
        _ => {}
    }
    Ok((tool, command))
}

/// The executable for `tool`: the project's own copy when the user allowed it for the project,
/// the installed one when they denied it or the project has none.
///
/// # Errors
///
/// [`FormatError::LocalToolNotAllowed`] when the user has not decided about the project's copy.
fn program(
    tool: &'static str,
    local: Option<LocalTool>,
    local_tools: &LocalFormatterChoices,
) -> Result<PathBuf, FormatError> {
    let Some(LocalTool { binary, scope }) = local else {
        return Ok(PathBuf::from(tool));
    };
    let allowed = is_allowed(tool, ProjectCode::Binary, &binary, scope, local_tools)?;
    Ok(if allowed { binary } else { PathBuf::from(tool) })
}

/// Whether Prettier must ignore project configs (`--no-config`): the project has a config that
/// runs code, and the user denied it. Any Prettier, also the installed one, would run it.
///
/// # Errors
///
/// [`FormatError::LocalToolNotAllowed`] when the user has not decided about the project.
fn skips_config(
    tool: &'static str,
    config: Option<ExecutableConfig>,
    local_tools: &LocalFormatterChoices,
) -> Result<bool, FormatError> {
    let Some(ExecutableConfig { file, scope }) = config else {
        return Ok(false);
    };
    is_allowed(tool, ProjectCode::Config, &file, scope, local_tools).map(|allowed| !allowed)
}

/// The stored choice about the project code at `path` for the project folder `scope`.
fn is_allowed(
    tool: &'static str,
    kind: ProjectCode,
    path: &Path,
    scope: PathBuf,
    local_tools: &LocalFormatterChoices,
) -> Result<bool, FormatError> {
    match local_formatter_choice(local_tools, &scope) {
        Some(LocalFormatterChoice::Allow) => Ok(true),
        Some(LocalFormatterChoice::Deny) => Ok(false),
        None => Err(FormatError::LocalToolNotAllowed {
            tool,
            kind,
            path: path.to_path_buf(),
            scope,
        }),
    }
}

/// The shell dialect of `path` when shfmt cannot format it.
///
/// Zsh files are highlighted as Shell, but shfmt versions before 3.13 read Zsh as Bash: they reject
/// valid files or rewrite code that means something else in Zsh. Fish files only get here when the
/// user picked Shell for them by hand; shfmt has no fish support.
fn unformatted_shell_dialect(path: &Path) -> Option<&'static str> {
    let extension = path.extension().and_then(OsStr::to_str).unwrap_or_default();
    if extension.eq_ignore_ascii_case("fish") {
        return Some("fish");
    }
    let is_zsh = ["zsh", "zsh-theme"]
        .iter()
        .any(|zsh| extension.eq_ignore_ascii_case(zsh))
        || path
            .file_name()
            .and_then(OsStr::to_str)
            .is_some_and(|name| {
                matches!(
                    name,
                    ".zshrc" | ".zshenv" | ".zprofile" | ".zlogin" | ".zlogout"
                )
            });
    is_zsh.then_some("Zsh")
}

/// The file name the formatter uses to pick a parser and match project settings.
///
/// Falls back to `default_name` when the buffer has no path or its file kind does not
/// match the manually selected language.
fn stdin_filename(
    language: LanguageId,
    tool: &str,
    path: Option<&Path>,
    default_name: &str,
) -> PathBuf {
    match path.and_then(Path::file_name).map(Path::new) {
        Some(name) if name == Path::new("composer.lock") && language == LanguageId::Json => {
            PathBuf::from("composer.json")
        }
        // Prettier cannot infer a parser for SVG, which CresoEdit treats as HTML.
        Some(name)
            if tool == "prettier"
                && language == LanguageId::Html
                && name
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case(OsStr::new("svg"))) =>
        {
            name.with_extension("html")
        }
        Some(name) if LanguageId::from_path(name) == language => name.to_path_buf(),
        _ => PathBuf::from(default_name),
    }
}

pub(super) fn rust_edition(directory: Option<&Path>) -> String {
    let Some((package_dir, manifest)) =
        directory
            .into_iter()
            .flat_map(Path::ancestors)
            .find_map(|dir| {
                let manifest = read_cargo_manifest(dir)?;
                manifest.get("package").is_some().then_some((dir, manifest))
            })
    else {
        return "2024".to_owned();
    };
    let package = manifest.get("package");
    let edition = package.and_then(|p| p.get("edition"));
    if let Some(edition) = edition.and_then(toml::Value::as_str) {
        return edition.to_owned();
    }
    if edition
        .and_then(|e| e.get("workspace"))
        .and_then(toml::Value::as_bool)
        == Some(true)
    {
        let workspace_dir = package
            .and_then(|p| p.get("workspace"))
            .and_then(toml::Value::as_str)
            .map(|relative| package_dir.join(relative));
        let workspace = workspace_dir.as_deref().map_or_else(
            || {
                package_dir.ancestors().find_map(|dir| {
                    let manifest = read_cargo_manifest(dir)?;
                    manifest.get("workspace").is_some().then_some(manifest)
                })
            },
            read_cargo_manifest,
        );
        if let Some(edition) = workspace
            .as_ref()
            .and_then(|m| m.get("workspace"))
            .and_then(|w| w.get("package"))
            .and_then(|p| p.get("edition"))
            .and_then(toml::Value::as_str)
        {
            return edition.to_owned();
        }
    }
    // Cargo uses edition 2015 when a package leaves the edition unspecified.
    "2015".to_owned()
}

fn read_cargo_manifest(directory: &Path) -> Option<toml::Value> {
    fs::read_to_string(directory.join("Cargo.toml"))
        .ok()?
        .parse()
        .ok()
}
