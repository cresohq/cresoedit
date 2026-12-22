//! Project-wide text search on a host with `rg` or, when it is missing, `grep`.

use crate::error::SshError;
use crate::fs::SKIPPED_DIRS;
use crate::quote::sh_quote;
use crate::runner::Runner;

/// What to search for.
#[expect(
    clippy::struct_excessive_bools,
    reason = "mirrors the independent toggles of the search panel"
)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchQuery {
    /// Text or regular expression.
    pub pattern: String,
    /// Treat `pattern` as a regular expression instead of literal text.
    pub regex: bool,
    /// Match upper and lower case exactly.
    pub case_sensitive: bool,
    /// Only match whole words.
    pub whole_word: bool,
    /// Leave out files ignored by `.gitignore`.
    pub respect_gitignore: bool,
    /// Stop after this many matching lines.
    pub max_lines: usize,
}

/// One matching line on the host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteHit {
    /// Path relative to the searched folder, with `/` separators.
    pub path: String,
    /// One-based line number.
    pub line: usize,
    /// The line's text without its line break.
    pub text: String,
}

/// Builds the search script for `root`.
fn search_script(root: &str, query: &SearchQuery) -> String {
    let pattern = sh_quote(&query.pattern);
    let mut rg = vec![
        "rg",
        "--null",
        "--line-number",
        "--no-heading",
        "--color",
        "never",
    ];
    let mut grep = vec!["grep", "-r", "-n", "-I", "--null"];
    if query.regex {
        grep.push("-E");
    } else {
        rg.push("-F");
        grep.push("-F");
    }
    if query.case_sensitive {
        rg.push("-s");
    } else {
        rg.push("-i");
        grep.push("-i");
    }
    if query.whole_word {
        rg.push("-w");
        grep.push("-w");
    }
    if !query.respect_gitignore {
        rg.push("--no-ignore");
    }
    let excludes = SKIPPED_DIRS
        .iter()
        .map(|dir| format!("--exclude-dir={}", sh_quote(dir)))
        .collect::<Vec<_>>()
        .join(" ");
    let globs = SKIPPED_DIRS
        .iter()
        .map(|dir| format!("-g {}", sh_quote(&format!("!{dir}/"))))
        .collect::<Vec<_>>()
        .join(" ");
    // Regular expressions use Rust syntax, which only ripgrep shares; `grep -E` would quietly
    // miss lines. Literal text falls back to `grep -F`.
    let fallback = if query.regex {
        // `(exit 4)` sets the status without leaving the group, so the marker below still runs.
        format!(
            "echo {NEEDS_RG} >&2; (exit 4)",
            NEEDS_RG = sh_quote(NEEDS_RG)
        )
    } else {
        format!("{grep} {excludes} -e {pattern} .", grep = grep.join(" "))
    };
    // The search's own exit status goes to stderr: `head` would hide it in the pipe's status.
    format!(
        "cd -- {root} || exit 2\n{{ if command -v rg >/dev/null 2>&1; then {rg} --path-separator / --hidden {globs} -e {pattern} . ; else {fallback} ; fi ; echo \"{EXIT_MARKER}$?\" >&2 ; }} | head -n {max}",
        root = sh_quote(root),
        rg = rg.join(" "),
        max = query.max_lines.max(1),
    )
}

/// Prefix of the line that reports the search's exit status on stderr.
const EXIT_MARKER: &str = "creso-search-exit:";

/// What the host says when a regular expression search needs ripgrep.
const NEEDS_RG: &str = "Regular expression search on this host needs ripgrep (rg). Install it there, or search for plain text.";

/// The search's exit status from `stderr` and the other error lines.
fn split_status(stderr: &str) -> (Option<i32>, String) {
    let mut code = None;
    let mut rest = Vec::new();
    for line in stderr.lines() {
        match line.strip_prefix(EXIT_MARKER) {
            Some(value) => code = value.trim().parse().ok(),
            None if !line.trim().is_empty() => rest.push(line.trim()),
            None => {}
        }
    }
    (code, rest.join(" "))
}

/// Searches every file below the remote folder `root`.
///
/// # Errors
///
/// Returns [`SshError::Remote`] when the folder cannot be searched (an invalid pattern, a
/// missing folder, a regular expression without ripgrep on the host), or a connection error.
pub fn search(
    runner: &dyn Runner,
    root: &str,
    query: &SearchQuery,
) -> Result<Vec<RemoteHit>, SshError> {
    if query.pattern.is_empty() {
        return Ok(Vec::new());
    }
    let output = runner.run(&search_script(root, query), None)?;
    let hits = parse_hits(&output.stdout);
    let (code, message) = split_status(&String::from_utf8_lossy(&output.stderr));
    // 0: matches, 1: none, 128 and up: stopped by `head` after enough lines. 2 and up with
    // matches: some files could not be read (the matches still count).
    let failed = code.map_or_else(
        || !output.success(),
        |code| (2..128).contains(&code) && hits.is_empty(),
    );
    if failed {
        let message = if message.is_empty() {
            output.stderr_summary()
        } else {
            message
        };
        return Err(SshError::Remote(message));
    }
    Ok(hits)
}

/// Parses `path\0line:text` records.
fn parse_hits(stdout: &[u8]) -> Vec<RemoteHit> {
    stdout
        .split(|byte| *byte == b'\n')
        .filter_map(|record| {
            let nul = record.iter().position(|byte| *byte == 0)?;
            let (path, rest) = record.split_at(nul);
            let rest = String::from_utf8_lossy(rest.get(1..).unwrap_or_default()).into_owned();
            let (line, text) = rest.split_once(':')?;
            let path = String::from_utf8_lossy(path);
            let path = path.strip_prefix("./").unwrap_or(&path).to_owned();
            Some(RemoteHit {
                path,
                line: line.parse().ok()?,
                text: text.strip_suffix('\r').unwrap_or(text).to_owned(),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests;
