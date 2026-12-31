//! Path normalization, filtering, URI decoding, and text helpers for external chat imports.

use std::fs;
use std::io::{self, BufRead};
use std::path::{Path, PathBuf};

use jiff::Timestamp;

/// Maximum UTF-8 bytes read for a single external JSONL line before skipping it.
const MAX_JSONL_LINE_BYTES: usize = 16 * 1024 * 1024;

/// Maximum characters for a generated fallback chat title.
const MAX_GENERATED_TITLE_CHARS: usize = 80;

/// Maximum UTF-8 bytes kept for one imported tool call output.
const MAX_TOOL_OUTPUT_BYTES: usize = 16 * 1024;

/// Maximum UTF-8 bytes kept for one tool call one-line summary.
const MAX_TOOL_SUMMARY_CHARS: usize = 160;

/// Normalizes a local project path for comparison, falling back cleanly if the folder is gone.
#[must_use]
pub(crate) fn normalize_project_path(path: &Path) -> PathBuf {
    let resolved = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    strip_windows_verbatim(resolved)
}

#[cfg(windows)]
fn strip_windows_verbatim(path: PathBuf) -> PathBuf {
    let text = path.to_string_lossy();
    let share = text.strip_prefix(r"\\?\UNC\");
    let plain = share
        .map(|rest| PathBuf::from(format!(r"\\{rest}")))
        .or_else(|| text.strip_prefix(r"\\?\").map(PathBuf::from));
    plain.unwrap_or(path)
}

#[cfg(not(windows))]
const fn strip_windows_verbatim(path: PathBuf) -> PathBuf {
    path
}

/// Returns whether two local project paths refer to the same directory.
#[must_use]
pub(crate) fn paths_match(a: &Path, b: &Path) -> bool {
    let a = normalize_project_path(a);
    let b = normalize_project_path(b);
    if cfg!(windows) {
        a.to_string_lossy()
            .eq_ignore_ascii_case(&b.to_string_lossy())
    } else {
        a == b
    }
}

/// Returns the temporary directory roots excluded from project discovery.
#[must_use]
pub(crate) fn default_temp_dirs() -> Vec<PathBuf> {
    const FIXED: &[&str] = if cfg!(unix) {
        &["/tmp", "/private/tmp", "/var/tmp", "/private/var/tmp"]
    } else {
        &[]
    };
    let mut dirs = vec![normalize_project_path(&std::env::temp_dir())];
    for candidate in FIXED {
        let path = PathBuf::from(candidate);
        if path.is_dir() {
            let norm = normalize_project_path(&path);
            if !dirs.contains(&norm) {
                dirs.push(norm);
            }
        }
    }
    dirs
}

/// Returns `true` when `path` is an existing project folder eligible for first-run discovery.
///
/// Leaves out missing folders, the user's home directory, temporary folders, and Git linked
/// worktrees belonging to another repository.
#[must_use]
pub(crate) fn is_eligible_project_dir(
    path: &Path,
    home: Option<&Path>,
    temp_dirs: &[PathBuf],
) -> bool {
    if !path.is_dir() {
        return false;
    }
    let canonical = normalize_project_path(path);
    if let Some(home) = home
        && paths_match(&canonical, home)
    {
        return false;
    }
    if temp_dirs
        .iter()
        .any(|temp| path_is_same_or_inside(&canonical, &normalize_project_path(temp)))
    {
        return false;
    }
    if is_linked_git_worktree(&canonical) {
        return false;
    }
    true
}

/// Returns `true` if `dir` is (or lies inside) a linked Git worktree belonging to another repo.
///
/// A linked worktree has a `.git` regular file pointing to `<repo>/.git/worktrees/<name>`, whose
/// directory contains a `commondir` file. A regular repository has a `.git` directory; a submodule
/// points into `.git/modules/` without a `commondir` file.
#[must_use]
pub(crate) fn is_linked_git_worktree(dir: &Path) -> bool {
    for ancestor in dir.ancestors() {
        let dot_git = ancestor.join(".git");
        let Ok(meta) = fs::symlink_metadata(&dot_git) else {
            continue;
        };
        if meta.is_dir() {
            return false;
        }
        if meta.is_file() {
            return git_file_points_to_worktree(ancestor, &dot_git);
        }
    }
    false
}

fn git_file_points_to_worktree(parent: &Path, dot_git: &Path) -> bool {
    let contents = match fs::read_to_string(dot_git) {
        Ok(contents) => contents,
        Err(err) => {
            tracing::warn!(path = %dot_git.display(), %err, "Could not read .git file");
            return false;
        }
    };
    let Some(raw) = contents
        .lines()
        .next()
        .and_then(|line| line.trim().strip_prefix("gitdir:"))
        .map(str::trim)
        .filter(|rest| !rest.is_empty())
    else {
        return false;
    };
    let gitdir = {
        let candidate = Path::new(raw);
        if candidate.is_absolute() {
            candidate.to_path_buf()
        } else {
            parent.join(candidate)
        }
    };
    if gitdir.join("commondir").is_file() {
        return true;
    }
    // Fallback if the target gitdir is unreachable: check standard `.git/worktrees/<name>` shape.
    gitdir
        .parent()
        .and_then(Path::file_name)
        .is_some_and(|name| name == "worktrees")
}

/// Decodes a `file://` URI (Unix or Windows) into a local [`PathBuf`].
#[must_use]
pub(crate) fn parse_file_uri(uri: &str) -> Option<PathBuf> {
    let trimmed = uri.trim();
    let rest = if let Some(after) = trimmed.strip_prefix("file://localhost/") {
        format!("/{after}")
    } else if let Some(after) = trimmed.strip_prefix("file://") {
        // Reject remote hosts (`file://otherhost/path`); local URIs start with `/`.
        if !after.starts_with('/') {
            return None;
        }
        after.to_owned()
    } else if trimmed.starts_with('/')
        || (trimmed.len() >= 3
            && trimmed
                .as_bytes()
                .first()
                .is_some_and(u8::is_ascii_alphabetic)
            && trimmed.as_bytes().get(1) == Some(&b':'))
    {
        return Some(PathBuf::from(trimmed));
    } else {
        return None;
    };

    let decoded = percent_decode(&rest)?;
    // Windows drive URI: `file:///C:/Users/...` decodes to `/C:/Users/...`.
    if let Some(win) = decoded.strip_prefix('/')
        && win.len() >= 2
        && win.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
        && win.as_bytes().get(1) == Some(&b':')
    {
        return Some(PathBuf::from(win));
    }
    if decoded.is_empty() {
        return None;
    }
    Some(PathBuf::from(decoded))
}

fn percent_decode(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes.get(i) == Some(&b'%')
            && let (Some(&hi), Some(&lo)) = (bytes.get(i + 1), bytes.get(i + 2))
            && let (Some(h), Some(l)) = (hex_nibble(hi), hex_nibble(lo))
        {
            out.push((h << 4) | l);
            i += 3;
            continue;
        }
        if let Some(&b) = bytes.get(i) {
            out.push(b);
        }
        i += 1;
    }
    String::from_utf8(out).ok()
}

const fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Parses an ISO-8601 or SQLite/Go UTC timestamp into positive Unix seconds.
///
/// Rejects sentinel zero dates such as `0001-01-01 00:00:00+00:00`.
#[must_use]
pub(crate) fn parse_timestamp_secs(raw: &str) -> Option<u64> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let ts = trimmed.parse::<Timestamp>().ok().or_else(|| {
        // SQLite/Go format uses a space instead of `T`: `2026-12-11 10:06:04.6416+00:00`.
        let normalized = trimmed.replacen(' ', "T", 1);
        normalized.parse::<Timestamp>().ok()
    })?;
    let secs = ts.as_second();
    u64::try_from(secs).ok().filter(|&s| s > 0)
}

/// Returns the file's last modified time in Unix seconds, or `0` if unavailable.
#[must_use]
pub(crate) fn file_mtime_secs(path: &Path) -> u64 {
    fs::metadata(path)
        .and_then(|meta| meta.modified())
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |dur| dur.as_secs())
}

/// Builds a readable one-line title from the start of a user message.
#[must_use]
pub(crate) fn title_from_first_message(text: &str) -> String {
    let mut single_line = String::new();
    for word in text.split_whitespace() {
        if !single_line.is_empty() {
            single_line.push(' ');
        }
        single_line.push_str(word);
        if single_line.chars().count() > MAX_GENERATED_TITLE_CHARS {
            break;
        }
    }
    truncate_chars(&single_line, MAX_GENERATED_TITLE_CHARS)
}

/// Truncates `text` to at most `max_chars` Unicode scalars, adding `…` when clipped.
#[must_use]
pub(crate) fn truncate_chars(text: &str, max_chars: usize) -> String {
    let trimmed = text.trim();
    match trimmed.char_indices().nth(max_chars) {
        Some((end, _)) => {
            let prefix = trimmed.get(..end).unwrap_or("").trim_end();
            format!("{prefix}…")
        }
        None => trimmed.to_owned(),
    }
}

/// Truncates a tool output to a bounded size while staying on UTF-8 boundaries.
#[must_use]
pub(crate) fn truncate_tool_output(text: &str) -> String {
    if text.len() <= MAX_TOOL_OUTPUT_BYTES {
        return text.to_owned();
    }
    let end = text.floor_char_boundary(MAX_TOOL_OUTPUT_BYTES);
    let prefix = text.get(..end).unwrap_or("");
    format!("{prefix}\n…")
}

/// Summarizes a tool call's JSON arguments into a concise one-line string.
#[must_use]
pub(crate) fn summarize_tool_args(args: &serde_json::Value) -> (String, Vec<PathBuf>) {
    let mut touched = Vec::new();
    let Some(obj) = args.as_object() else {
        if let Some(text) = args.as_str() {
            return (
                truncate_chars(&collapse_whitespace(text), MAX_TOOL_SUMMARY_CHARS),
                touched,
            );
        }
        return (String::new(), touched);
    };

    for key in [
        "file_path",
        "path",
        "Path",
        "target_file",
        "TargetFile",
        "AbsolutePath",
    ] {
        if let Some(path) = obj.get(key).and_then(serde_json::Value::as_str)
            && !path.is_empty()
        {
            touched.push(PathBuf::from(path));
        }
    }

    for key in [
        "command",
        "CommandLine",
        "cmd",
        "file_path",
        "path",
        "Path",
        "target_file",
        "TargetFile",
        "pattern",
        "query",
        "Query",
        "url",
        "description",
        "toolSummary",
    ] {
        if let Some(val) = obj.get(key).and_then(serde_json::Value::as_str) {
            let clean = collapse_whitespace(val);
            if !clean.is_empty() {
                return (truncate_chars(&clean, MAX_TOOL_SUMMARY_CHARS), touched);
            }
        }
    }
    (String::new(), touched)
}

fn collapse_whitespace(text: &str) -> String {
    let mut out = String::new();
    for word in text.split_whitespace() {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
        if out.chars().count() > MAX_TOOL_SUMMARY_CHARS + 1 {
            break;
        }
    }
    out
}

/// Returns whether `path` is equal to or nested inside `root` (case-insensitive on Windows).
fn path_is_same_or_inside(path: &Path, root: &Path) -> bool {
    if cfg!(windows) {
        let p = path.to_string_lossy().to_ascii_lowercase();
        let r = root.to_string_lossy().to_ascii_lowercase();
        let r = r.trim_end_matches(['\\', '/']);
        p == r
            || p.strip_prefix(r)
                .is_some_and(|rest| rest.starts_with('\\') || rest.starts_with('/'))
    } else {
        path == root || path.starts_with(root)
    }
}

/// Result of reading one bounded line from an external JSONL file.
pub(crate) enum BoundedLine {
    /// End of file reached.
    Eof,
    /// A line within the size cap was read into the caller's buffer.
    Line,
    /// A line exceeded the safety cap and was discarded without allocating unbounded memory.
    TooLong,
}

/// Reads the next line up to `MAX_JSONL_LINE_BYTES`; longer lines are drained and skipped.
pub(crate) fn read_bounded_line(
    reader: &mut impl BufRead,
    out: &mut String,
) -> io::Result<BoundedLine> {
    out.clear();
    let mut raw: Vec<u8> = Vec::new();
    let mut oversized = false;

    loop {
        let buf = reader.fill_buf()?;
        if buf.is_empty() {
            break;
        }
        let newline_pos = buf.iter().position(|&b| b == b'\n');
        let take = newline_pos.map_or(buf.len(), |pos| pos + 1);
        if !oversized {
            if raw.len().saturating_add(take) <= MAX_JSONL_LINE_BYTES {
                raw.extend_from_slice(buf.get(..take).unwrap_or(&[]));
            } else {
                oversized = true;
                raw.clear();
            }
        }
        reader.consume(take);
        if newline_pos.is_some() {
            break;
        }
    }

    if oversized {
        return Ok(BoundedLine::TooLong);
    }
    if raw.is_empty() {
        return Ok(BoundedLine::Eof);
    }
    *out = match String::from_utf8(raw) {
        Ok(text) => text,
        Err(err) => String::from_utf8_lossy(err.as_bytes()).into_owned(),
    };
    Ok(BoundedLine::Line)
}

/// Cheaply extracts `"timestamp":"..."` from a JSONL line without allocating a full DOM.
#[must_use]
pub(crate) fn extract_json_timestamp_secs(line: &str) -> Option<u64> {
    let key = "\"timestamp\"";
    let start = line.find(key)? + key.len();
    let rest = line.get(start..)?.trim_start();
    let rest = rest.strip_prefix(':')?.trim_start();
    let rest = rest.strip_prefix('"')?;
    let end = rest.find('"')?;
    parse_timestamp_secs(rest.get(..end)?)
}

/// Read at most the last 64 KiB, even for long rollouts.
pub(super) fn latest_timestamp(path: &Path) -> Option<u64> {
    use std::io::{Read as _, Seek as _, SeekFrom};
    let read = || -> std::io::Result<Option<u64>> {
        let mut file = std::fs::File::open(path)?;
        let start = file.metadata()?.len().saturating_sub(65536);
        file.seek(SeekFrom::Start(start))?;
        let mut bytes = Vec::new();
        file.take(65536).read_to_end(&mut bytes)?;
        Ok(String::from_utf8_lossy(&bytes)
            .lines()
            .rev()
            .find_map(extract_json_timestamp_secs))
    };
    read()
        .inspect_err(
            |err| tracing::warn!(%err,path=%path.display(),"Could not read transcript tail"),
        )
        .ok()
        .flatten()
}
