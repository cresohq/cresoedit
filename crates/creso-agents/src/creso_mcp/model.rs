//! Pure data models, repository filtering, activity time formatting, and size capping for
//! CresoEdit's built-in read-only MCP server.

use std::collections::HashMap;
use std::fs;
use std::path::{Component, Path, PathBuf};

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{
    INACTIVE_AGENT_MAX_AGE_SECS, MAX_DIAGNOSTICS, MAX_EDITED_FILES_PER_AGENT, MAX_OPEN_TABS,
    MAX_SELECTION_BYTES,
};

/// Normalized lifecycle status exposed by `list_active_agents`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentStatus {
    /// Currently generating, running tools, or connecting.
    Working,
    /// Paused waiting for user approval or plan review.
    WaitingForApproval,
    /// Finished its turn, but background tasks still run or a wake-up is pending.
    Background,
    /// Idle or finished its last turn.
    Idle,
    /// Last turn or connection ended with an error.
    Failed,
}

impl AgentStatus {
    /// Stable wire string for JSON output.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Working => "working",
            Self::WaitingForApproval => "waiting_for_approval",
            Self::Background => "background",
            Self::Idle => "idle",
            Self::Failed => "failed",
        }
    }

    /// Returns `true` when the agent is running, also in the background, or waiting for approval.
    #[must_use]
    pub const fn is_active(self) -> bool {
        matches!(
            self,
            Self::Working | Self::WaitingForApproval | Self::Background
        )
    }
}

/// Snapshot of one chat session published from the workspace registry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentSnapshotEntry {
    /// Workspace-local chat identifier.
    pub chat_id: String,
    /// Display title of the chat (never message contents).
    pub title: String,
    /// Agent provider display name (e.g. `"Claude Code"`, `"Codex"`).
    pub provider: String,
    /// Active model identifier, when known.
    pub model: Option<String>,
    /// Current session status.
    pub status: AgentStatus,
    /// Owning project root in CresoEdit.
    pub project_root: PathBuf,
    /// Working directory where the agent CLI runs (may be a linked worktree).
    pub cwd: PathBuf,
    /// Git branch if already cached by the caller; filled off-thread when `None`.
    pub branch: Option<String>,
    /// Deduplicated files edited during this chat (`collect_chat_edited_files`).
    pub edited_files: Vec<String>,
    /// Unix epoch seconds of the chat's last activity (`updated_at_secs`).
    pub updated_at_secs: u64,
    /// Whether the chat is archived (excluded from `list_active_agents`).
    pub archived: bool,
    /// Whether the chat is a hidden ephemeral oneshot session (excluded).
    pub ephemeral: bool,
}

/// Identity of the chat session that owns a per-session MCP token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallerIdentity {
    /// Chat identifier of the calling session.
    pub chat_id: String,
    /// Canonical project root the session belongs to.
    pub project_root: PathBuf,
    /// Actual working directory of the calling session (may be a worktree).
    pub cwd: PathBuf,
    /// Tool groups the session may call.
    pub access: super::ToolAccess,
}

/// Repository identity and current branch resolved from `.git` metadata without spawning `git`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RepoIdentity {
    /// Canonical shared `.git` directory (`commondir` for linked worktrees).
    pub common_dir: Option<PathBuf>,
    /// Current branch name, or detached commit prefix.
    pub branch: Option<String>,
}

/// 1-based cursor coordinates inside the active editor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CursorSnapshot {
    /// 1-based line number.
    pub line: usize,
    /// 1-based character column.
    pub column: usize,
}

/// Selected text and its 1-based range inside the active editor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SelectionSnapshot {
    /// Start position (1-based).
    pub start: CursorSnapshot,
    /// End position (1-based).
    pub end: CursorSnapshot,
    /// Selected text (may be pre-truncated on the UI thread or by [`format_editor_state`]).
    pub text: String,
    /// True if `text` was already truncated before formatting.
    #[serde(default)]
    pub truncated: bool,
}

/// One open tab in the editor window.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenTabSnapshot {
    /// Project-relative path when inside the project, otherwise absolute path or title.
    pub path: String,
    /// True when the buffer has unsaved edits.
    pub unsaved: bool,
    /// True for the currently active tab.
    pub active: bool,
}

/// Snapshot of the open editor window for one project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditorSnapshot {
    /// Project root that was queried.
    pub project_root: PathBuf,
    /// Whether an editor window is currently open for this project.
    pub window_open: bool,
    /// Active document path (project-relative when inside the project).
    pub active_file: Option<String>,
    /// Current cursor position in the active text editor.
    pub cursor: Option<CursorSnapshot>,
    /// Current non-empty selection in the active text editor.
    pub selection: Option<SelectionSnapshot>,
    /// Open tabs in window order.
    pub open_tabs: Vec<OpenTabSnapshot>,
}

/// Severity of one diagnostic entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiagnosticSeverity {
    Error,
    Warning,
    Information,
    Hint,
}

impl DiagnosticSeverity {
    /// Stable wire string for JSON output.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Warning => "warning",
            Self::Information => "information",
            Self::Hint => "hint",
        }
    }
}

/// One diagnostic reported by language tools for an open file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiagnosticSnapshot {
    /// Absolute file path on disk.
    pub absolute_path: PathBuf,
    /// Display path (project-relative when inside the project).
    pub display_path: String,
    /// 1-based line number.
    pub line: usize,
    /// 1-based column number.
    pub column: usize,
    /// Severity level.
    pub severity: DiagnosticSeverity,
    /// Diagnostic message text.
    pub message: String,
    /// Optional diagnostic code.
    pub code: Option<String>,
    /// Source tool / extension identifier.
    pub source: String,
}

/// Snapshot of diagnostics for one project window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiagnosticsSnapshot {
    /// Whether an editor window is currently open for this project.
    pub window_open: bool,
    /// Sorted diagnostics for open files in that window.
    pub items: Vec<DiagnosticSnapshot>,
}

/// Resolves the Git common directory and active branch for `path` by reading `.git` files
/// directly (no subprocesses). Safe to call on a background thread.
#[must_use]
pub fn resolve_repo_identity(path: &Path) -> RepoIdentity {
    let start = if path.is_file() {
        path.parent().unwrap_or(path)
    } else {
        path
    };
    let Some(git_dir) = find_git_dir(start) else {
        return RepoIdentity::default();
    };
    let common_dir = resolve_common_dir(&git_dir);
    let branch = read_head_branch(&git_dir);
    RepoIdentity {
        common_dir: Some(common_dir),
        branch,
    }
}

fn find_git_dir(start: &Path) -> Option<PathBuf> {
    let mut current = start;
    loop {
        let candidate = current.join(".git");
        if candidate.is_dir() {
            return Some(fs::canonicalize(&candidate).unwrap_or(candidate));
        }
        if candidate.is_file() {
            let contents = fs::read_to_string(&candidate).ok()?;
            let raw = contents
                .lines()
                .find_map(|line| line.trim().strip_prefix("gitdir:"))?
                .trim();
            if raw.is_empty() {
                return None;
            }
            let target = Path::new(raw);
            let joined = if target.is_absolute() {
                target.to_path_buf()
            } else {
                current.join(target)
            };
            return Some(fs::canonicalize(&joined).unwrap_or(joined));
        }
        current = current.parent()?;
    }
}

fn resolve_common_dir(git_dir: &Path) -> PathBuf {
    let commondir_file = git_dir.join("commondir");
    if let Ok(raw) = fs::read_to_string(&commondir_file) {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            let target = Path::new(trimmed);
            let joined = if target.is_absolute() {
                target.to_path_buf()
            } else {
                git_dir.join(target)
            };
            return fs::canonicalize(&joined).unwrap_or(joined);
        }
    }
    git_dir.to_path_buf()
}

fn read_head_branch(git_dir: &Path) -> Option<String> {
    let head = fs::read_to_string(git_dir.join("HEAD")).ok()?;
    let trimmed = head.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(branch) = trimmed.strip_prefix("ref: refs/heads/") {
        return Some(branch.trim().to_owned());
    }
    if let Some(reference) = trimmed.strip_prefix("ref:") {
        return Some(reference.trim().to_owned());
    }
    let short: String = trimmed.chars().take(7).collect();
    (!short.is_empty()).then(|| format!("detached@{short}"))
}

/// Returns `true` when two paths belong to the same repository (same canonical Git common dir,
/// including linked worktrees, or same canonical project root when outside Git).
#[must_use]
pub fn same_repository(
    a_root: &Path,
    a_repo: &RepoIdentity,
    b_root: &Path,
    b_repo: &RepoIdentity,
) -> bool {
    match (&a_repo.common_dir, &b_repo.common_dir) {
        (Some(a), Some(b)) => a == b,
        (None, None) => canonical_or_lexical(a_root) == canonical_or_lexical(b_root),
        _ => false,
    }
}

fn canonical_or_lexical(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| normalize_lexical(path))
}

fn normalize_lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if matches!(out.components().next_back(), Some(Component::Normal(_))) {
                    out.pop();
                } else {
                    out.push(component.as_os_str());
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Formats `updated_at_secs` into `(iso_8601_utc, relative_age)` relative to `now_secs`.
#[must_use]
pub fn format_activity_time(updated_at_secs: u64, now_secs: u64) -> (Option<String>, String) {
    if updated_at_secs == 0 {
        return (None, String::from("unknown"));
    }
    let iso = i64::try_from(updated_at_secs)
        .ok()
        .and_then(|secs| Timestamp::from_second(secs).ok())
        .map(|ts| ts.to_string());
    let elapsed = now_secs.saturating_sub(updated_at_secs);
    let relative = if elapsed < 60 {
        String::from("just now")
    } else if elapsed < 3600 {
        let mins = elapsed / 60;
        if mins == 1 {
            String::from("1 minute ago")
        } else {
            format!("{mins} minutes ago")
        }
    } else if elapsed < 86_400 {
        let hours = elapsed / 3600;
        if hours == 1 {
            String::from("1 hour ago")
        } else {
            format!("{hours} hours ago")
        }
    } else {
        let days = elapsed / 86_400;
        if days == 1 {
            String::from("1 day ago")
        } else {
            format!("{days} days ago")
        }
    };
    (iso, relative)
}

/// Truncates `text` to at most `max_bytes` on a valid UTF-8 character boundary.
#[must_use]
pub fn truncate_utf8(text: &str, max_bytes: usize) -> (&str, bool) {
    if text.len() <= max_bytes {
        return (text, false);
    }
    let mut end = max_bytes;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    (text.get(..end).unwrap_or(text), true)
}

/// Filters `agents` to the calling chat's repository and formats the JSON payload for
/// `list_active_agents`.
#[must_use]
pub fn filter_and_format_agents(
    agents: &[AgentSnapshotEntry],
    caller: &CallerIdentity,
    now_secs: u64,
) -> Value {
    let mut repo_cache: HashMap<PathBuf, RepoIdentity> = HashMap::new();
    let mut resolve_cached = |path: &Path| -> RepoIdentity {
        if let Some(found) = repo_cache.get(path) {
            return found.clone();
        }
        let resolved = resolve_repo_identity(path);
        repo_cache.insert(path.to_path_buf(), resolved.clone());
        resolved
    };

    let caller_repo = {
        let from_cwd = resolve_cached(&caller.cwd);
        if from_cwd.common_dir.is_some() {
            from_cwd
        } else {
            resolve_cached(&caller.project_root)
        }
    };

    let mut matched: Vec<(&AgentSnapshotEntry, bool, Option<String>)> = Vec::new();
    for entry in agents {
        if entry.archived || entry.ephemeral {
            continue;
        }
        let entry_repo = {
            let from_cwd = resolve_cached(&entry.cwd);
            if from_cwd.common_dir.is_some() {
                from_cwd
            } else {
                resolve_cached(&entry.project_root)
            }
        };
        let is_self = entry.chat_id == caller.chat_id
            && canonical_or_lexical(&entry.project_root)
                == canonical_or_lexical(&caller.project_root);
        if !is_self
            && !same_repository(
                &caller.project_root,
                &caller_repo,
                &entry.project_root,
                &entry_repo,
            )
        {
            continue;
        }
        let within_window = entry.updated_at_secs > 0
            && now_secs.saturating_sub(entry.updated_at_secs) <= INACTIVE_AGENT_MAX_AGE_SECS;
        if !is_self && !entry.status.is_active() && !within_window {
            continue;
        }
        // Prefer the live `.git/HEAD` branch over any potentially stale cached value.
        let branch = entry_repo.branch.or_else(|| entry.branch.clone());
        matched.push((entry, is_self, branch));
    }

    matched.sort_by(|(a, a_self, _), (b, b_self, _)| {
        let a_ts = effective_updated_at(a, now_secs);
        let b_ts = effective_updated_at(b, now_secs);
        b_self
            .cmp(a_self)
            .then_with(|| b.status.is_active().cmp(&a.status.is_active()))
            .then_with(|| b_ts.cmp(&a_ts))
            .then_with(|| a.chat_id.cmp(&b.chat_id))
    });

    let items: Vec<Value> = matched
        .into_iter()
        .map(|(entry, is_self, branch)| {
            format_agent_entry(entry, is_self, branch.as_deref(), now_secs)
        })
        .collect();

    json!({
        "calling_chat_id": caller.chat_id,
        "project_path": caller.cwd.to_string_lossy(),
        "branch": caller_repo.branch,
        "inactive_window_hours": INACTIVE_AGENT_MAX_AGE_SECS / 3600,
        "agents": items,
    })
}

const fn effective_updated_at(entry: &AgentSnapshotEntry, now_secs: u64) -> u64 {
    if entry.status.is_active() {
        if entry.updated_at_secs > now_secs {
            entry.updated_at_secs
        } else {
            now_secs
        }
    } else {
        entry.updated_at_secs
    }
}

fn format_agent_entry(
    entry: &AgentSnapshotEntry,
    is_self: bool,
    branch: Option<&str>,
    now_secs: u64,
) -> Value {
    let (iso, relative) = format_activity_time(effective_updated_at(entry, now_secs), now_secs);
    let total_edited = entry.edited_files.len();
    let shown_edited: Vec<&str> = entry
        .edited_files
        .iter()
        .take(MAX_EDITED_FILES_PER_AGENT)
        .map(String::as_str)
        .collect();
    let edited_truncated = total_edited.saturating_sub(shown_edited.len());
    let mut obj = json!({
        "chat_id": entry.chat_id,
        "title": entry.title,
        "agent": entry.provider,
        "model": entry.model,
        "status": entry.status.as_str(),
        "path": entry.cwd.to_string_lossy(),
        "branch": branch,
        "edited_files": shown_edited,
        "last_activity": iso,
        "last_activity_relative": relative,
        "is_calling_chat": is_self,
    });
    if edited_truncated > 0
        && let Some(map) = obj.as_object_mut()
    {
        map.insert(
            String::from("edited_files_truncated"),
            json!(edited_truncated),
        );
    }
    obj
}

/// Formats `snapshot` into the JSON payload returned by `get_editor_state`, enforcing size caps.
#[must_use]
pub fn format_editor_state(snapshot: &EditorSnapshot) -> Value {
    if !snapshot.window_open {
        return json!({
            "window_open": false,
            "project_path": snapshot.project_root.to_string_lossy(),
            "message": "No open editor window for this project or worktree.",
            "active_file": null,
            "cursor": null,
            "selection": null,
            "open_tabs": [],
        });
    }

    let selection = snapshot.selection.as_ref().map(|sel| {
        let (text, cap_truncated) = truncate_utf8(&sel.text, MAX_SELECTION_BYTES);
        json!({
            "start": sel.start,
            "end": sel.end,
            "text": text,
            "truncated": sel.truncated || cap_truncated,
        })
    });

    let total_tabs = snapshot.open_tabs.len();
    let shown_tabs: Vec<&OpenTabSnapshot> = snapshot.open_tabs.iter().take(MAX_OPEN_TABS).collect();
    let truncated_tabs = total_tabs.saturating_sub(shown_tabs.len());

    let mut payload = json!({
        "window_open": true,
        "project_path": snapshot.project_root.to_string_lossy(),
        "active_file": snapshot.active_file,
        "cursor": snapshot.cursor,
        "selection": selection,
        "open_tabs": shown_tabs,
    });
    if truncated_tabs > 0
        && let Some(map) = payload.as_object_mut()
    {
        map.insert(String::from("open_tabs_truncated"), json!(truncated_tabs));
    }
    payload
}

/// Formats `snapshot` into the JSON payload returned by `get_diagnostics`, applying an optional
/// `file` filter and capping the output count.
#[must_use]
pub fn format_diagnostics(
    snapshot: &DiagnosticsSnapshot,
    file_filter: Option<&str>,
    project_root: &Path,
) -> Value {
    if !snapshot.window_open {
        return json!({
            "window_open": false,
            "message": "No open editor window for this project or worktree.",
            "total_count": 0,
            "truncated_count": 0,
            "diagnostics": [],
        });
    }

    let normalized_filter = file_filter
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(|raw| {
            let path = Path::new(raw);
            let abs = if path.is_absolute() {
                canonical_or_lexical(path)
            } else {
                canonical_or_lexical(&project_root.join(path))
            };
            (raw.to_owned(), normalize_lexical(path), abs)
        });

    let filtered: Vec<&DiagnosticSnapshot> = snapshot
        .items
        .iter()
        .filter(|item| {
            let Some((raw, rel_norm, abs_norm)) = &normalized_filter else {
                return true;
            };
            let item_abs = canonical_or_lexical(&item.absolute_path);
            let item_rel = normalize_lexical(Path::new(&item.display_path));
            item.display_path == *raw || item_rel == *rel_norm || item_abs == *abs_norm
        })
        .collect();

    let total_count = filtered.len();
    let shown: Vec<Value> = filtered
        .into_iter()
        .take(MAX_DIAGNOSTICS)
        .map(|item| {
            json!({
                "file": item.display_path,
                "line": item.line,
                "column": item.column,
                "severity": item.severity.as_str(),
                "message": item.message,
                "code": item.code,
                "source": item.source,
            })
        })
        .collect();
    let truncated_count = total_count.saturating_sub(shown.len());

    json!({
        "window_open": true,
        "total_count": total_count,
        "truncated_count": truncated_count,
        "diagnostics": shown,
    })
}
