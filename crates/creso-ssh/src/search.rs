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
        format!("echo {NEEDS_RG} >&2; exit 4", NEEDS_RG = sh_quote(NEEDS_RG))
    } else {
        format!("{grep} {excludes} -e {pattern} .", grep = grep.join(" "))
    };
    // The search's own exit status goes to stderr: `head` would hide it in the pipe's status.
    format!(
        "cd -- {root} || exit 2\n{{ if command -v rg >/dev/null 2>&1; then {rg} --hidden {globs} -e {pattern} . ; else {fallback} ; fi ; echo \"{EXIT_MARKER}$?\" >&2 ; }} | head -n {max}",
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
mod tests {
    use super::*;
    use crate::runner::LocalShell;
    use std::error::Error;

    fn query(pattern: &str) -> SearchQuery {
        SearchQuery {
            pattern: pattern.to_owned(),
            regex: false,
            case_sensitive: false,
            whole_word: false,
            respect_gitignore: true,
            max_lines: 100,
        }
    }

    #[test]
    fn parses_matches() {
        let hits = parse_hits(b"./src/a.rs\x0012:fn main() {}\r\nb:c.txt\x003:x: y\nbroken\n");
        assert_eq!(
            hits,
            [
                RemoteHit {
                    path: "src/a.rs".into(),
                    line: 12,
                    text: "fn main() {}".into()
                },
                RemoteHit {
                    path: "b:c.txt".into(),
                    line: 3,
                    text: "x: y".into()
                },
            ]
        );
    }

    #[test]
    fn searches_a_folder() -> Result<(), Box<dyn Error>> {
        let dir = tempfile::tempdir()?;
        std::fs::create_dir_all(dir.path().join("src"))?;
        std::fs::create_dir_all(dir.path().join("node_modules"))?;
        std::fs::write(dir.path().join("src/lib.rs"), "let Needle = 1;\nnothing\n")?;
        std::fs::write(dir.path().join("node_modules/x.js"), "needle\n")?;
        let root = dir.path().to_str().ok_or("utf-8")?;
        let hits = search(&LocalShell, root, &query("needle"))?;
        assert_eq!(hits.len(), 1, "{hits:?}");
        assert_eq!(
            hits.first().map(|h| (h.path.as_str(), h.line)),
            Some(("src/lib.rs", 1))
        );
        let mut exact = query("needle");
        exact.case_sensitive = true;
        exact.respect_gitignore = false;
        let none = search(&LocalShell, root, &exact)?;
        assert!(none.iter().all(|hit| hit.text.contains("needle")));
        assert_eq!(search(&LocalShell, root, &query(""))?.len(), 0);
        Ok(())
    }

    #[test]
    fn limits_and_flags_are_in_the_script() {
        let mut q = query("a'b");
        q.regex = true;
        q.whole_word = true;
        q.max_lines = 7;
        let script = search_script("/srv/app", &q);
        assert!(script.contains("-e 'a'\\''b'"));
        assert!(script.contains("head -n 7"));
        assert!(
            !script.contains("grep -r"),
            "regex never falls back to grep -E"
        );
        assert!(!script.contains(" -F"));
        assert!(script.contains("rg --null --line-number --no-heading --color never -i -w"));
        let literal = search_script("/srv/app", &query("x"));
        assert!(literal.contains("grep -r -n -I --null -F -i"));
    }

    #[test]
    fn reports_failures_hidden_by_the_pipe() -> Result<(), Box<dyn Error>> {
        assert_eq!(
            split_status("rg: bad\ncreso-search-exit:2\n"),
            (Some(2), "rg: bad".to_owned())
        );
        let dir = tempfile::tempdir()?;
        let missing = dir.path().join("gone");
        let err = search(&LocalShell, missing.to_str().ok_or("utf-8")?, &query("x"));
        assert!(matches!(err, Err(SshError::Remote(_))), "{err:?}");
        // An unbalanced regex is refused by rg, or by the missing-rg message.
        let mut bad = query("(");
        bad.regex = true;
        let err = search(&LocalShell, dir.path().to_str().ok_or("utf-8")?, &bad);
        assert!(matches!(err, Err(SshError::Remote(_))), "{err:?}");
        Ok(())
    }
}
