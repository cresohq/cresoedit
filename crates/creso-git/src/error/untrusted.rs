//! Git's refusal to open a repository in a folder another user owns ("dubious ownership").

use std::path::{Path, PathBuf};

/// How Git's refusal starts.
const REFUSAL: &str = "fatal: detected dubious ownership in repository at '";
/// How Git starts the command it suggests for allowing a folder.
const TRUST_COMMAND: &str = "git config --global --add safe.directory ";

/// A repository Git refuses to open until its folder is listed in `safe.directory`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UntrustedRepository {
    /// The folder that was opened. The repository may start in a folder above it.
    pub path: PathBuf,
    /// The command that allows the folder, exactly as Git printed it.
    pub trust_command: String,
}

impl UntrustedRepository {
    /// Reads the refusal from Git's untranslated error output, or returns `None` when Git
    /// failed for another reason.
    ///
    /// The command is taken from the output instead of being built from `path`: only Git knows
    /// where the repository starts and how it spells the path (`%(prefix)///server/share/…` for
    /// a Windows share).
    ///
    /// Users paste the command into a terminal, and Git's errors repeat text from the folder
    /// (its name, or a path in a `.git` file), line breaks included. So Git's own first error
    /// must be the refusal, with one command line that ends after the path.
    pub(crate) fn from_stderr(path: &Path, stderr: &str) -> Option<Self> {
        let error = stderr.lines().find(|line| line.starts_with("fatal: "))?;
        if !error.starts_with(REFUSAL) {
            return None;
        }
        let mut commands = stderr
            .lines()
            .map(str::trim)
            .filter(|line| line.starts_with(TRUST_COMMAND));
        let trust_command = commands.next()?;
        if commands.next().is_some() || !is_one_word(trust_command.strip_prefix(TRUST_COMMAND)?) {
            return None;
        }
        Some(Self {
            path: path.to_path_buf(),
            trust_command: trust_command.to_owned(),
        })
    }
}

/// Whether a shell reads `text` as a single word, quoted the way Git does it: in single quotes
/// (`'` and `!` as `'\''` and `'\!'`), or bare when it has only harmless characters.
fn is_one_word(text: &str) -> bool {
    let quoted = text
        .strip_prefix('\'')
        .and_then(|rest| rest.strip_suffix('\''));
    quoted.map_or_else(
        || {
            !text.is_empty()
                && text
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "+,-./:=@_^".contains(c))
        },
        |inner| {
            !inner
                .replace(r"'\''", "")
                .replace(r"'\!'", "")
                .contains('\'')
        },
    )
}

#[cfg(test)]
mod tests;
