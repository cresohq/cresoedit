//! Format open buffers through language-specific tools that read from standard input.

use std::env;
use std::fs;
use std::io::{self, Read as _, Seek as _, Write as _};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use thiserror::Error;
use wait_timeout::ChildExt as _;

use crate::LanguageId;

const FORMAT_TIMEOUT: Duration = Duration::from_secs(15);

/// A formatter could not produce a replacement buffer.
#[derive(Debug, Error)]
pub enum FormatError {
    /// The active language has no formatter integration.
    #[error("No formatter available for {0}")]
    Unsupported(&'static str),
    /// The formatter executable could not be found.
    #[error("{0} not found. Install it to format this file.")]
    MissingTool(&'static str),
    /// The formatter did not exit within the time limit.
    #[error("{0} timed out")]
    Timeout(&'static str),
    /// The formatter exited unsuccessfully or did not return text.
    #[error("{tool}: {message}")]
    Failed {
        /// Name of the formatter executable.
        tool: &'static str,
        /// Diagnostic returned by the formatter.
        message: String,
    },
    /// The temporary streams or formatter process could not be accessed.
    #[error("Formatter I/O: {0}")]
    Io(#[from] io::Error),
}

/// Name of the formatter executable used for `language`, or `None` when it has no formatter.
#[must_use]
pub const fn formatter_tool(language: LanguageId) -> Option<&'static str> {
    match formatter_spec(language) {
        Some((tool, _)) => Some(tool),
        None => None,
    }
}

const fn formatter_spec(language: LanguageId) -> Option<(&'static str, &'static str)> {
    Some(match language {
        LanguageId::Rust => ("rustfmt", "untitled.rs"),
        LanguageId::Go => ("gofmt", "untitled.go"),
        LanguageId::Shell => ("shfmt", "untitled.bash"),
        LanguageId::Python => ("ruff", "untitled.py"),
        LanguageId::JavaScript => ("biome", "untitled.js"),
        LanguageId::Jsx => ("biome", "untitled.jsx"),
        LanguageId::TypeScript => ("biome", "untitled.ts"),
        LanguageId::Tsx => ("biome", "untitled.tsx"),
        LanguageId::Json => ("biome", "untitled.json"),
        _ => return None,
    })
}

/// Formats a text snapshot without saving it. A path lets the formatter find project settings.
///
/// Run this on a background thread because it waits for an external process.
///
/// # Errors
///
/// Returns an error for unsupported languages, missing or failing tools, and I/O errors.
pub fn format_document(
    language: LanguageId,
    path: Option<&Path>,
    project_root: Option<&Path>,
    source: &str,
) -> Result<String, FormatError> {
    format_document_within(language, path, project_root, source, FORMAT_TIMEOUT)
}

/// Like [`format_document`], but stops the formatter after `timeout`.
///
/// # Errors
///
/// Returns an error for unsupported languages, missing or failing tools, timeouts, and I/O errors.
pub fn format_document_within(
    language: LanguageId,
    path: Option<&Path>,
    project_root: Option<&Path>,
    source: &str,
    timeout: Duration,
) -> Result<String, FormatError> {
    let directory = path
        .and_then(Path::parent)
        .filter(|parent| !parent.as_os_str().is_empty())
        .or(project_root);
    let (tool, mut command) = formatter_command(language, path, directory)?;
    if let Some(directory) = directory {
        command.current_dir(directory);
    }
    run_formatter(tool, &mut command, source, timeout)
}

fn formatter_command(
    language: LanguageId,
    path: Option<&Path>,
    directory: Option<&Path>,
) -> Result<(&'static str, Command), FormatError> {
    let (tool, default_name) = formatter_spec(language)
        .ok_or_else(|| FormatError::Unsupported(language.display_name()))?;
    let filename = match path.and_then(Path::file_name).map(Path::new) {
        Some(name) if name == Path::new("composer.lock") && language == LanguageId::Json => {
            Path::new("composer.json")
        }
        Some(name) if LanguageId::from_path(name) == language => name,
        _ => Path::new(default_name),
    };

    let mut command = Command::new(tool);
    match tool {
        "rustfmt" => {
            command.args(["--emit", "stdout", "--edition", &rust_edition(directory)]);
        }
        "shfmt" => {
            command.arg("--filename").arg(filename);
        }
        "ruff" => {
            command
                .args(["format", "--stdin-filename"])
                .arg(filename)
                .arg("-");
        }
        "biome" => {
            command.args(["format", "--stdin-file-path"]).arg(filename);
        }
        _ => {}
    }
    Ok((tool, command))
}

fn rust_edition(directory: Option<&Path>) -> String {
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

fn run_formatter(
    tool: &'static str,
    command: &mut Command,
    source: &str,
    timeout: Duration,
) -> Result<String, FormatError> {
    // Files keep stdin, stdout and stderr independent of pipe buffer limits while we wait.
    let mut stdin = tempfile::tempfile()?;
    stdin.write_all(source.as_bytes())?;
    stdin.rewind()?;
    let mut stdout = tempfile::tempfile()?;
    let mut stderr = tempfile::tempfile()?;

    let path = env::var_os("PATH").unwrap_or_default();
    let home_bins = dirs::home_dir()
        .into_iter()
        .flat_map(|home| [home.join(".cargo/bin"), home.join(".local/bin")]);
    let system_bins = ["/opt/homebrew/bin", "/usr/local/bin", "/usr/local/go/bin"];
    if let Ok(path) = env::join_paths(
        env::split_paths(&path)
            .filter(|path| path.is_absolute())
            .chain(home_bins)
            .chain(system_bins.map(PathBuf::from)),
    ) {
        command.env("PATH", path);
    }
    let mut child = command
        .stdin(stdin)
        .stdout(stdout.try_clone()?)
        .stderr(stderr.try_clone()?)
        .spawn()
        .map_err(|err| match err.kind() {
            io::ErrorKind::NotFound => FormatError::MissingTool(tool),
            _ => FormatError::Io(err),
        })?;
    let Some(status) = child.wait_timeout(timeout)? else {
        let _ = child.kill();
        child.wait()?;
        return Err(FormatError::Timeout(tool));
    };
    if !status.success() {
        stderr.rewind()?;
        let mut diagnostic = Vec::new();
        stderr.take(4096).read_to_end(&mut diagnostic)?;
        let diagnostic = String::from_utf8_lossy(&diagnostic);
        let message = diagnostic
            .lines()
            .map(str::trim)
            .find(|line| !line.is_empty())
            .map_or_else(
                || status.to_string(),
                |line| line.chars().take(240).collect(),
            );
        return Err(FormatError::Failed { tool, message });
    }
    stdout.rewind()?;
    let mut formatted = String::new();
    stdout.read_to_string(&mut formatted)?;
    if formatted.trim().is_empty() && !source.trim().is_empty() {
        return Err(FormatError::Failed {
            tool,
            message: "No formatted text returned".to_owned(),
        });
    }
    if formatted.contains("\r\n") {
        formatted = formatted.replace("\r\n", "\n");
    }
    Ok(formatted)
}

#[cfg(test)]
mod tests {
    use std::process::Command;
    use std::time::Duration;

    use super::{
        FORMAT_TIMEOUT, FormatError, LanguageId, formatter_command, formatter_tool, run_formatter,
        rust_edition,
    };

    #[test]
    fn uses_file_kind_for_stdin_and_honors_manual_language_selection()
    -> Result<(), Box<dyn std::error::Error>> {
        use std::path::Path;

        for (language, filename, expected) in [
            (LanguageId::Json, "config.jsonc", "config.jsonc"),
            (LanguageId::Tsx, "scratch.txt", "untitled.tsx"),
            (LanguageId::Shell, ".bashrc", ".bashrc"),
        ] {
            let (_, command) = formatter_command(language, Some(Path::new(filename)), None)?;
            assert_eq!(command.get_args().last(), Some(expected.as_ref()));
        }
        assert!(matches!(
            formatter_command(LanguageId::Sql, None, None),
            Err(FormatError::Unsupported("SQL"))
        ));
        assert_eq!(formatter_tool(LanguageId::Rust), Some("rustfmt"));
        assert_eq!(formatter_tool(LanguageId::Tsx), Some("biome"));
        assert_eq!(formatter_tool(LanguageId::Sql), None);
        Ok(())
    }

    #[test]
    fn detects_cargo_edition_for_workspace_members_and_legacy_packages()
    -> Result<(), Box<dyn std::error::Error>> {
        use std::fs;

        let workspace = tempfile::tempdir()?;
        let member = workspace.path().join("member");
        fs::create_dir(&member)?;
        fs::write(
            workspace.path().join("Cargo.toml"),
            "[workspace.package]\nedition = '2021'\n",
        )?;
        fs::write(
            member.join("Cargo.toml"),
            "[package]\nedition.workspace = true\n",
        )?;
        assert_eq!(rust_edition(Some(&member)), "2021");
        fs::write(member.join("Cargo.toml"), "[package]\nname = 'member'\n")?;
        assert_eq!(rust_edition(Some(&member)), "2015");
        assert_eq!(rust_edition(None), "2024");
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn reads_large_buffers_and_rejects_failed_or_empty_output() -> Result<(), FormatError> {
        let source = "// 🦀\n".repeat(16_384);
        assert_eq!(
            run_formatter("cat", &mut Command::new("cat"), &source, FORMAT_TIMEOUT)?,
            source
        );
        assert!(matches!(
            run_formatter("false", &mut Command::new("false"), &source, FORMAT_TIMEOUT),
            Err(FormatError::Failed { .. })
        ));
        assert!(matches!(
            run_formatter("true", &mut Command::new("true"), &source, FORMAT_TIMEOUT),
            Err(FormatError::Failed { .. })
        ));
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn stops_formatters_that_exceed_the_timeout() {
        let mut command = Command::new("sleep");
        command.arg("5");
        assert!(matches!(
            run_formatter("sleep", &mut command, "", Duration::from_millis(50)),
            Err(FormatError::Timeout("sleep"))
        ));
    }
}
