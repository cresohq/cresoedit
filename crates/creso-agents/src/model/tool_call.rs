use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};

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
}

impl ToolCallInfo {
    /// Applies a later update of the same call. Partial updates can omit the tool name, title,
    /// output, and subagent details, so only the fields they carry replace the known ones. A
    /// call never goes back to [`ToolCallStatus::Pending`]: an update with that status (such as
    /// one that only adds a subagent's answer) keeps the known status.
    pub fn merge_update(&mut self, incoming: Self) {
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
    /// Clickable decision buttons supplied by the protocol adapter.
    pub options: Vec<PermissionOption>,
}

impl PermissionRequest {
    /// Applies the current automatic approval policy to this request.
    pub fn can_auto_approve(
        &self,
        mode: super::ApprovalMode,
        workspace_root: Option<&Path>,
    ) -> bool {
        match mode {
            super::ApprovalMode::Ask => false,
            super::ApprovalMode::Auto => {
                !self.crosses_sandbox_boundary
                    && workspace_root.is_some_and(|root| self.is_safe_for_auto(root))
            }
            super::ApprovalMode::AutoApprove => true,
        }
    }

    /// Evaluates whether this request is safe to approve automatically in [`ApprovalMode::Auto`](super::ApprovalMode::Auto).
    ///
    /// Allows read-only inspection, workspace-scoped file edits (excluding sensitive secret files),
    /// and standard local build/test/inspect commands while still prompting for destructive,
    /// privileged, network-mutating, or out-of-workspace operations.
    pub fn is_safe_for_auto(&self, workspace_root: &Path) -> bool {
        let title_lower = self.title.to_ascii_lowercase();
        let tool_lower = self
            .tool_name
            .as_deref()
            .unwrap_or_default()
            .to_ascii_lowercase();

        if let Some(cmd) = self
            .command
            .as_deref()
            .map(str::trim)
            .filter(|c| !c.is_empty())
        {
            return is_safe_shell_command(cmd);
        }

        if tool_lower.contains("command")
            || title_lower.contains("command")
            || title_lower.contains("shell")
        {
            let detail = self.detail.trim();
            return !detail.is_empty() && is_safe_shell_command(detail);
        }

        if let Some(path) = &self.file_path {
            return is_safe_workspace_path(path, workspace_root);
        }

        let is_read_or_search = [
            "read", "search", "grep", "glob", "find", "list", "inspect", "view", "fetch", "think",
        ]
        .iter()
        .any(|kw| tool_lower.contains(kw) || title_lower.contains(kw));
        if is_read_or_search {
            return true;
        }

        let is_workspace_file_edit = tool_lower.contains("file")
            || tool_lower.contains("edit")
            || tool_lower.contains("write")
            || tool_lower.contains("patch")
            || title_lower.contains("edit file")
            || title_lower.contains("write file");
        if is_workspace_file_edit {
            let detail_lower = self.detail.to_ascii_lowercase();
            return !detail_lower.contains(".env")
                && !detail_lower.contains("/etc/")
                && !detail_lower.contains(".ssh")
                && !detail_lower.contains("..");
        }

        false
    }
}

fn is_safe_workspace_path(path: &Path, workspace_root: &Path) -> bool {
    if path.components().any(|c| matches!(c, Component::ParentDir)) {
        return false;
    }
    let resolved = if path.is_absolute() {
        path.to_path_buf()
    } else {
        workspace_root.join(path)
    };
    if !resolved.starts_with(workspace_root) {
        return false;
    }
    let is_env_file = resolved
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|name| {
            name.eq_ignore_ascii_case(".env") || name.to_ascii_lowercase().starts_with(".env.")
        });
    let lower = resolved.to_string_lossy().to_ascii_lowercase();
    !is_env_file
        && !lower.contains("/.git/config")
        && !lower.contains(".ssh/")
        && !lower.contains("credentials")
}

fn is_safe_shell_command(command: &str) -> bool {
    let trimmed = command.trim();
    if trimmed.is_empty() {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    let forbidden_tokens = [
        "rm ",
        "rm\t",
        "rmdir",
        "sudo",
        "su ",
        "chmod",
        "chown",
        "kill ",
        "pkill",
        "killall",
        "dd ",
        "mkfs",
        "shutdown",
        "reboot",
        "git push",
        "git reset --hard",
        "git clean",
        "git checkout --",
        "git rebase",
        "git merge",
        "curl ",
        "wget ",
        "ssh ",
        "scp ",
        "rsync ",
        "docker ",
        "kubectl ",
        "terraform ",
        "npm publish",
        "cargo publish",
        "brew install",
        "brew uninstall",
        "pip install",
        "|",
        ">",
        "$(",
        "`",
    ];
    if forbidden_tokens.iter().any(|tok| lower.contains(tok)) {
        return false;
    }

    // Split chained commands (`&&`, `||`, `;`) and require every segment to be safe.
    for segment in split_shell_segments(trimmed) {
        let seg = segment.trim();
        if seg.is_empty() {
            continue;
        }
        if !is_safe_single_command(seg) {
            return false;
        }
    }
    true
}

fn split_shell_segments(command: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut start = 0;
    let bytes = command.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let is_sep = bytes.get(i) == Some(&b';')
            || (bytes.get(i) == Some(&b'&') && bytes.get(i + 1) == Some(&b'&'))
            || (bytes.get(i) == Some(&b'|') && bytes.get(i + 1) == Some(&b'|'));
        if is_sep {
            if let Some(slice) = command.get(start..i) {
                parts.push(slice);
            }
            i += if bytes.get(i) == Some(&b';') { 1 } else { 2 };
            start = i;
        } else {
            i += 1;
        }
    }
    if let Some(tail) = command.get(start..) {
        parts.push(tail);
    }
    parts
}

fn is_safe_single_command(segment: &str) -> bool {
    let mut tokens = segment.split_whitespace();
    let Some(first) = tokens.next() else {
        return false;
    };
    let bin = Path::new(first)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(first);
    match bin {
        "ls" | "pwd" | "cat" | "head" | "tail" | "wc" | "rg" | "grep" | "find" | "fd" | "tree"
        | "which" | "echo" | "printf" | "stat" | "file" | "diff" | "sort" | "uniq" | "cd"
        | "pytest" | "vitest" | "jest" | "check.sh" => true,
        "git" => matches!(
            tokens.next(),
            Some("status" | "diff" | "log" | "show" | "branch" | "rev-parse" | "ls-files")
        ),
        "cargo" => matches!(
            tokens.next(),
            Some("check" | "test" | "clippy" | "fmt" | "build" | "doc" | "metadata" | "tree")
        ),
        "npm" | "pnpm" | "yarn" | "bun" => matches!(
            tokens.next(),
            Some("test" | "run" | "lint" | "typecheck" | "check" | "build")
        ),
        "go" => matches!(tokens.next(), Some("test" | "vet" | "build" | "list")),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_mode_approves_safe_actions_and_blocks_risky_ones() {
        let root = Path::new("/tmp/project");
        let safe_cmd = PermissionRequest {
            request_id: String::from("1"),
            title: String::from("Run command"),
            detail: String::from("cargo test --workspace && git status"),
            tool_name: Some(String::from("command")),
            command: Some(String::from("cargo test --workspace && git status")),
            file_path: None,
            crosses_sandbox_boundary: false,
            options: Vec::new(),
        };
        assert!(safe_cmd.is_safe_for_auto(root));

        let risky_cmd = PermissionRequest {
            command: Some(String::from("rm -rf target && git push --force")),
            ..safe_cmd
        };
        assert!(!risky_cmd.is_safe_for_auto(root));

        let safe_edit = PermissionRequest {
            request_id: String::from("2"),
            title: String::from("Edit file"),
            detail: String::from("src/main.rs"),
            tool_name: Some(String::from("edit_file")),
            command: None,
            file_path: Some(PathBuf::from("/tmp/project/src/main.rs")),
            crosses_sandbox_boundary: false,
            options: Vec::new(),
        };
        assert!(safe_edit.is_safe_for_auto(root));

        let outside_edit = PermissionRequest {
            file_path: Some(PathBuf::from("/etc/hosts")),
            ..safe_edit
        };
        assert!(!outside_edit.is_safe_for_auto(root));
    }
}
