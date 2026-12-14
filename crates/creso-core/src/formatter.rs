//! Format open buffers through language-specific tools that read from standard input.

use std::io::{self, Read as _, Seek as _, Write as _};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use thiserror::Error;
use wait_timeout::ChildExt as _;

use crate::LanguageId;
use command::{default_tool, formatter_command};

pub mod choice;
mod command;
pub mod install;
mod prettier_config;
mod project_lookup;
mod trust;

pub use trust::{
    LocalFormatterChoice, LocalFormatterChoices, ProjectCode, local_formatter_choice,
    local_formatter_key,
};

const FORMAT_TIMEOUT: Duration = Duration::from_secs(15);
/// What rustup's `rustfmt` proxy prints when the toolchain lacks the rustfmt component.
const RUSTUP_MISSING_COMPONENT: &str = "is not installed for the toolchain";

/// A formatter could not produce a replacement buffer.
#[derive(Debug, Error)]
pub enum FormatError {
    /// The active language has no formatter integration.
    #[error("No formatter available for {0}")]
    Unsupported(&'static str),
    /// The formatter executable could not be found.
    #[error("{0} not found. Install it to format this file.")]
    MissingTool(&'static str),
    /// The project has its own copy of the formatter or a formatter config that runs code, and
    /// the user has not decided yet whether it may run (see [`LocalFormatterChoice`]).
    #[error(
        "This project's {} ({}) needs your permission: run Format Document in its file to allow \
         or deny it",
        kind.label(tool),
        path.display()
    )]
    LocalToolNotAllowed {
        /// Name of the formatter executable.
        tool: &'static str,
        /// Whether the project's executable or its config needs the permission.
        kind: ProjectCode,
        /// The project's executable or config file.
        path: PathBuf,
        /// The folder the choice is stored for (see [`local_formatter_key`]).
        scope: PathBuf,
    },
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
///
/// For JavaScript, TypeScript, and JSON this is Biome; a project with only a Prettier config is
/// formatted with Prettier instead, and errors name the tool that actually ran.
#[must_use]
pub const fn formatter_tool(language: LanguageId) -> Option<&'static str> {
    default_tool(language)
}

/// Formatter output: the text and the executable that produced it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormattedText {
    /// Name of the formatter executable that ran (for example `prettier` instead of the default
    /// `biome` when the project only has a Prettier config).
    pub tool: &'static str,
    /// The formatted buffer.
    pub text: String,
}

/// Formats a text snapshot without saving it. A path lets the formatter find project settings.
///
/// A formatter that belongs to the project (`node_modules/.bin/prettier`) runs only when
/// `local_tools` allows it for that project; denied projects use the installed formatter, and
/// projects without a choice fail with [`FormatError::LocalToolNotAllowed`]. The same choice
/// covers a Prettier config that runs code (see [`ProjectCode::Config`]): denied projects format
/// with `--no-config`.
///
/// Run this on a background thread because it waits for an external process.
///
/// # Errors
///
/// Returns an error for unsupported languages, missing or failing tools, a project formatter the
/// user has not decided on, and I/O errors.
pub fn format_document(
    language: LanguageId,
    path: Option<&Path>,
    project_root: Option<&Path>,
    local_tools: &LocalFormatterChoices,
    source: &str,
) -> Result<String, FormatError> {
    format_document_within(
        language,
        path,
        project_root,
        local_tools,
        source,
        FORMAT_TIMEOUT,
    )
    .map(|formatted| formatted.text)
}

/// Like [`format_document`], but stops the formatter after `timeout`.
///
/// # Errors
///
/// Returns an error for unsupported languages, missing or failing tools, a project formatter the
/// user has not decided on, timeouts, and I/O errors.
pub fn format_document_within(
    language: LanguageId,
    path: Option<&Path>,
    project_root: Option<&Path>,
    local_tools: &LocalFormatterChoices,
    source: &str,
    timeout: Duration,
) -> Result<FormattedText, FormatError> {
    let directory = path
        .and_then(Path::parent)
        .filter(|parent| !parent.as_os_str().is_empty())
        .or(project_root);
    let (tool, mut command) =
        formatter_command(language, path, directory, project_root, local_tools)?;
    if let Some(directory) = directory {
        command.current_dir(directory);
    }
    let text = run_formatter(tool, &mut command, source, timeout)?;
    Ok(FormattedText { tool, text })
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

    crate::child_env::sanitize(command);
    crate::search_path::apply(command);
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
        // rustup's proxy stands in for a toolchain component that is not installed.
        if diagnostic.contains(RUSTUP_MISSING_COMPONENT) {
            return Err(FormatError::MissingTool(tool));
        }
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
mod tests;
