mod mcp;
mod shell;

use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};

pub use self::mcp::McpCall;
use self::shell::is_safe_shell_command;

/// Execution status of a single agent tool call rendered in the chat timeline.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ToolCallStatus {
    /// Tool call announced but not yet executing.
    #[default]
    Pending,
    /// Tool call currently running.
    Running,
    /// Tool call finished successfully.
    Completed,
    /// Tool call failed or was rejected.
    Failed,
}

/// Structured representation of a tool execution (shell command, file edit, search, etc.).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolCallInfo {
    /// Provider-assigned identifier for correlating incremental updates.
    pub call_id: String,
    /// Tool name or kind (e.g. `"edit_file"`, `"run_command"`, `"read_file"`).
    pub name: String,
    /// Human-readable one-line summary of the call.
    pub summary: String,
    /// Optional truncated output or diff excerpt.
    pub output: Option<String>,
    /// Current lifecycle state.
    pub status: ToolCallStatus,
    /// Workspace files touched by this tool call (clickable in CresoEdit).
    pub touched_files: Vec<PathBuf>,
    /// Set when this call hands work to a subagent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subagent: Option<super::SubagentInfo>,
    /// The launch call of the subagent that made this call.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_call_id: Option<String>,
    /// Set when the call goes to a tool of an MCP server.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mcp: Option<McpCall>,
}

impl ToolCallInfo {
    /// The call as first shown when no earlier update of it is known: arguments or a result
    /// without the MCP server's name do not make it an MCP call.
    #[must_use]
    pub fn into_new_call(mut self) -> Self {
        self.mcp = self.mcp.filter(McpCall::is_identified);
        if let Some(mcp) = self.mcp.as_mut() {
            mcp.result = None;
        }
        self
    }

    /// Applies a later update of the same call. Partial updates can omit the tool name, title,
    /// output, and subagent details, so only the fields they carry replace the known ones. A
    /// call never goes back to [`ToolCallStatus::Pending`]: an update with that status (such as
    /// one that only adds a subagent's answer) keeps the known status.
    pub fn merge_update(&mut self, mut incoming: Self) {
        let mcp_result = incoming.mcp.as_mut().and_then(|mcp| mcp.result.take());
        if incoming.status != ToolCallStatus::Pending {
            self.status = incoming.status;
        }
        if !incoming.name.is_empty() {
            self.name = incoming.name;
        }
        if !incoming.summary.is_empty() {
            self.summary = incoming.summary;
        }
        if incoming.output.is_some() {
            self.output = incoming.output;
        }
        for path in incoming.touched_files {
            if !self.touched_files.contains(&path) {
                self.touched_files.push(path);
            }
        }
        match (&mut self.subagent, incoming.subagent) {
            (Some(known), Some(update)) => known.merge(update),
            (known @ None, update) => *known = update,
            (Some(_), None) => {}
        }
        if incoming.parent_call_id.is_some() {
            self.parent_call_id = incoming.parent_call_id;
        }
        match (&mut self.mcp, incoming.mcp) {
            (Some(known), Some(update)) => known.merge(update),
            // Arguments or a result without a name belong to an MCP call only when the call is
            // already known as one.
            (known @ None, Some(update)) if update.is_identified() => *known = Some(update),
            _ => {}
        }
        // The result text fills in only where no other update set the output, so an output
        // from `rawOutput` is never replaced by a later update's content.
        if self.mcp.is_some() && self.output.is_none() {
            self.output = mcp_result;
        }
    }
}

/// Semantic intent of an approval option shown in the inline permission bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PermissionOptionKind {
    /// Approve this single invocation.
    AllowOnce,
    /// Approve this tool/pattern for the remainder of the session.
    AllowAlways,
    /// Reject this single invocation.
    RejectOnce,
    /// Reject and block this pattern.
    RejectAlways,
}

/// One clickable choice inside a [`PermissionRequest`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PermissionOption {
    /// Protocol-specific option ID echoed back in the approval response.
    pub option_id: String,
    /// Button label shown to the user.
    pub label: String,
    /// Visual style / semantic role.
    pub kind: PermissionOptionKind,
}

/// Pending user approval request emitted by an agent before executing a sensitive action.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PermissionRequest {
    /// Opaque JSON-RPC correlation ID to answer the request.
    pub request_id: String,
    /// Short headline (e.g. `"Run shell command"` or `"Edit workspace.rs"`).
    pub title: String,
    /// Detailed preview of the command or change.
    pub detail: String,
    /// Optional tool name.
    pub tool_name: Option<String>,
    /// Optional shell command being requested.
    pub command: Option<String>,
    /// Optional file path being modified.
    pub file_path: Option<PathBuf>,
    /// The provider requested approval to cross its sandbox boundary.
    #[serde(default)]
    pub crosses_sandbox_boundary: bool,
    /// Structured MCP server name when the request targets an MCP tool call.
    #[serde(default)]
    pub mcp_server: Option<String>,
    /// Clickable decision buttons supplied by the protocol adapter.
    pub options: Vec<PermissionOption>,
}

impl PermissionRequest {
    /// Returns `true` when this permission request targets CresoEdit's own read-only MCP server
    /// with no shell command or file edit attached.
    #[must_use]
    pub fn is_builtin_cresoedit_mcp(&self) -> bool {
        self.mcp_server.as_deref() == Some(crate::creso_mcp::CRESOEDIT_MCP_SERVER_KEY)
            && self.command.is_none()
            && self.file_path.is_none()
    }

    /// Applies the current automatic approval policy to this request without assuming the
    /// session attached CresoEdit's built-in MCP server.
    pub fn can_auto_approve(
        &self,
        mode: super::ApprovalMode,
        workspace_root: Option<&Path>,
    ) -> bool {
        self.can_auto_approve_with_builtin_mcp(mode, workspace_root, false)
    }

    /// Applies the current automatic approval policy to this request.
    ///
    /// Built-in `cresoedit` read-only MCP calls are auto-approved only when
    /// `builtin_mcp_attached` is `true` for the calling session, preventing untrusted external
    /// configs from spoofing auto-approval when the setting is off or on SSH/targeted sessions.
    pub fn can_auto_approve_with_builtin_mcp(
        &self,
        mode: super::ApprovalMode,
        workspace_root: Option<&Path>,
        builtin_mcp_attached: bool,
    ) -> bool {
        if builtin_mcp_attached && self.is_builtin_cresoedit_mcp() {
            return true;
        }
        match mode {
            super::ApprovalMode::Ask => false,
            super::ApprovalMode::Auto => {
                !self.crosses_sandbox_boundary
                    && workspace_root.is_some_and(|root| self.is_safe_for_auto(root))
            }
            super::ApprovalMode::AutoApprove => true,
        }
    }

    /// The option an automatic approval picks: one that lasts for the session, so the agent does
    /// not ask again, else one for this call only.
    pub fn auto_approve_option(&self) -> Option<String> {
        let of_kind =
            |kind: PermissionOptionKind| self.options.iter().find(|option| option.kind == kind);
        let once = of_kind(PermissionOptionKind::AllowOnce);
        // Keep a later switch to Auto or disabling the built-in MCP server effective.
        let only_once = self.crosses_sandbox_boundary || self.is_builtin_cresoedit_mcp();
        once.filter(|_| only_once)
            .or_else(|| of_kind(PermissionOptionKind::AllowAlways))
            .or(once)
            .or_else(|| self.options.first())
            .map(|option| option.option_id.clone())
    }

    /// Whether this asks to accept a plan and leave plan mode (Claude Code sends that as a
    /// permission request whose options name the mode to go on in).
    pub fn is_plan_approval(&self) -> bool {
        self.options
            .iter()
            .any(|option| option.option_id.starts_with("exit-plan"))
    }

    /// The option that rejects the plan this asks to accept, or `None` when it asks for something
    /// else. Unlike [`Self::is_plan_approval`], this knows the options of Qwen Code as well.
    #[must_use]
    pub fn plan_rejection(&self) -> Option<&str> {
        let of_qwen = |option: &PermissionOption| option.option_id == "restore_previous";
        if !self.is_plan_approval() && !self.options.iter().any(of_qwen) {
            return None;
        }
        let of_kind = |kind| self.options.iter().find(move |option| option.kind == kind);
        of_kind(PermissionOptionKind::RejectOnce)
            .or_else(|| of_kind(PermissionOptionKind::RejectAlways))
            .map(|option| option.option_id.as_str())
    }

    /// Evaluates whether this request is safe to approve automatically in [`ApprovalMode::Auto`](super::ApprovalMode::Auto).
    ///
    /// Decides strictly on the structured tool kind (`tool_name`), extracted `command`, and
    /// `file_path` — never on free-form `title` or `detail` text. Allows read-only inspection,
    /// single-file workspace edits (excluding sensitive files and symlinks escaping the
    /// workspace), and allowlisted read/build/test commands without dangerous flags or shell
    /// redirections.
    pub fn is_safe_for_auto(&self, workspace_root: &Path) -> bool {
        let Some(raw_kind) = self
            .tool_name
            .as_deref()
            .map(str::trim)
            .filter(|name| !name.is_empty())
        else {
            if let Some(cmd) = self.command.as_deref() {
                let trimmed = cmd.trim();
                return !trimmed.is_empty() && is_safe_shell_command(trimmed);
            }
            return self
                .file_path
                .as_deref()
                .is_some_and(|path| is_safe_workspace_path(path, workspace_root));
        };

        match classify_tool_kind(raw_kind) {
            PermissionToolKind::ReadOnly => true,
            PermissionToolKind::FileEdit => self
                .file_path
                .as_deref()
                .is_some_and(|path| is_safe_workspace_path(path, workspace_root)),
            PermissionToolKind::Execute => self
                .command
                .as_deref()
                .map(str::trim)
                .filter(|cmd| !cmd.is_empty())
                .is_some_and(is_safe_shell_command),
            PermissionToolKind::Unknown => false,
        }
    }
}

/// Structured tool category recognized by [`PermissionRequest::is_safe_for_auto`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PermissionToolKind {
    ReadOnly,
    FileEdit,
    Execute,
    Unknown,
}

/// Maps a structured tool kind or tool name to a [`PermissionToolKind`].
fn classify_tool_kind(tool_name: &str) -> PermissionToolKind {
    match tool_name.trim().to_ascii_lowercase().as_str() {
        "read" | "read_file" | "search" | "grep" | "glob" | "find" | "think" | "fetch" => {
            PermissionToolKind::ReadOnly
        }
        "edit"
        | "delete"
        | "move"
        | "edit_file"
        | "write"
        | "write_file"
        | "delete_file"
        | "move_file"
        | "patch"
        | "apply_patch"
        | "str_replace"
        | "replace_file_content"
        | "write_to_file"
        | "notebook_edit"
        | "file_change"
        | "filechange"
        | "item/filechange/requestapproval" => PermissionToolKind::FileEdit,
        "execute"
        | "exec"
        | "command"
        | "shell"
        | "bash"
        | "run_command"
        | "run_shell_command"
        | "commandexecution"
        | "command_execution"
        | "item/commandexecution/requestapproval" => PermissionToolKind::Execute,
        _ => PermissionToolKind::Unknown,
    }
}

/// Returns `true` if `path` resolves strictly inside `workspace_root` and is not a sensitive file.
#[must_use]
pub fn is_safe_workspace_path(path: &Path, workspace_root: &Path) -> bool {
    if path.as_os_str().is_empty() || workspace_root.as_os_str().is_empty() {
        return false;
    }
    if has_disallowed_path_syntax(path) {
        return false;
    }

    let norm_root = normalize_lexical_path(workspace_root);
    if norm_root.as_os_str().is_empty() {
        return false;
    }

    let joined = if path.is_absolute() {
        path.to_path_buf()
    } else {
        norm_root.join(path)
    };
    let norm_resolved = normalize_lexical_path(&joined);

    if let Ok(canon_root) = std::fs::canonicalize(&norm_root) {
        let Some(checked_target) = resolve_target_within_root(&norm_resolved, &canon_root) else {
            return false;
        };
        if is_sensitive_path(&checked_target) {
            return false;
        }
    } else if !norm_resolved.starts_with(&norm_root) || norm_resolved == norm_root {
        return false;
    }

    !is_sensitive_path(&norm_resolved)
}

/// Rejects NUL bytes, `..` traversal components, and unexpanded leading `~` home prefixes.
fn has_disallowed_path_syntax(path: &Path) -> bool {
    path.to_string_lossy().contains('\0') || has_parent_or_tilde(path)
}

/// Whether `path` has a `..` or starts in a home folder (`~`).
pub(crate) fn has_parent_or_tilde(path: &Path) -> bool {
    if path.components().any(|c| matches!(c, Component::ParentDir)) {
        return true;
    }
    matches!(
        path.components().find(|c| !matches!(c, Component::CurDir)),
        Some(Component::Normal(first)) if first.to_string_lossy().starts_with('~')
    )
}

/// Lexically normalizes `.` and `..` components without touching the filesystem.
pub(crate) fn normalize_lexical_path(path: &Path) -> PathBuf {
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

/// Resolves `target` against a canonical `canon_root`, rejecting symlinks that escape the root
/// or dangle to unknown destinations.
fn resolve_target_within_root(target: &Path, canon_root: &Path) -> Option<PathBuf> {
    let mut cursor = target;
    let mut tail = Vec::new();
    loop {
        if let Ok(canon_anc) = std::fs::canonicalize(cursor) {
            if !canon_anc.starts_with(canon_root) {
                return None;
            }
            if tail.is_empty() {
                return (canon_anc != canon_root).then_some(canon_anc);
            }
            let mut rebuilt = canon_anc;
            for part in tail.into_iter().rev() {
                rebuilt.push(part);
            }
            return (rebuilt.starts_with(canon_root) && rebuilt != canon_root).then_some(rebuilt);
        }
        // Dangling symlinks fail `canonicalize()` while still showing up in `symlink_metadata()`.
        if std::fs::symlink_metadata(cursor).is_ok_and(|meta| meta.file_type().is_symlink()) {
            return None;
        }
        let file_name = cursor.file_name()?;
        tail.push(file_name.to_os_string());
        cursor = cursor.parent()?;
    }
}

/// Returns `true` if `path` targets a sensitive secret, system, or repository-control location.
fn is_sensitive_path(path: &Path) -> bool {
    let is_env_file = path
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|name| {
            let lower = name.to_ascii_lowercase();
            lower == ".env" || lower.starts_with(".env.") || lower == ".envrc"
        });
    if is_env_file {
        return true;
    }

    for component in path.components() {
        if let Component::Normal(part) = component {
            let lower = part.to_string_lossy().to_ascii_lowercase();
            if matches!(lower.as_str(), ".git" | ".ssh") {
                return true;
            }
        }
    }

    let normalized = path
        .to_string_lossy()
        .replace('\\', "/")
        .to_ascii_lowercase();
    normalized == "/etc"
        || normalized.starts_with("/etc/")
        || normalized == "/private/etc"
        || normalized.starts_with("/private/etc/")
        || normalized.contains("credentials")
}

#[cfg(test)]
mod tests;
