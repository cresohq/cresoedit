use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};

use super::{ChatMessage, ToolCallInfo, ToolCallStatus};

impl ToolCallInfo {
    /// Returns `true` when this tool call modifies, creates, deletes, or moves files.
    #[must_use]
    pub fn is_file_edit(&self) -> bool {
        if self.touched_files.is_empty() {
            return false;
        }
        let name = self.name.trim().to_ascii_lowercase();
        if !name.is_empty() {
            return is_edit_tool_name(&name);
        }
        let summary = self.summary.trim().to_ascii_lowercase();
        is_edit_tool_summary(&summary)
    }
}

/// Collects deduplicated workspace file paths edited during a chat conversation.
///
/// Paths inside `cwd` are normalized relative to `cwd` so absolute and relative variants collapse
/// to the same entry. Preserves the order in which files were first edited and ignores failed or
/// not-yet-started tool calls.
#[must_use]
pub fn collect_chat_edited_files<'a>(
    messages: impl IntoIterator<Item = &'a ChatMessage>,
    cwd: &Path,
) -> Vec<PathBuf> {
    let normalized_cwd = normalize_lexical_path(cwd);
    let mut seen = HashSet::new();
    let mut files = Vec::new();

    let mut push_path = |raw: &Path| {
        if let Some(normalized) = normalize_chat_path(raw, &normalized_cwd)
            && seen.insert(normalized.clone())
        {
            files.push(normalized);
        }
    };

    for message in messages {
        for call in &message.tool_calls {
            if matches!(
                call.status,
                ToolCallStatus::Pending | ToolCallStatus::Failed
            ) || !call.is_file_edit()
            {
                continue;
            }
            for path in &call.touched_files {
                push_path(path);
            }
        }
        if let Some(checkpoint) = &message.checkpoint {
            for path in checkpoint.changed_paths() {
                push_path(path);
            }
        }
    }

    files
}

fn is_edit_tool_name(name: &str) -> bool {
    if matches!(
        name,
        "read"
            | "read file"
            | "view file"
            | "view file outline"
            | "view code item"
            | "search"
            | "grep"
            | "grep search"
            | "find"
            | "find by name"
            | "glob"
            | "list dir"
            | "run"
            | "execute"
            | "shell"
            | "run command"
            | "commandexecution"
            | "command execution"
            | "web"
            | "fetch"
            | "web search"
            | "websearch"
            | "think"
    ) {
        return false;
    }

    if matches!(
        name,
        "edit"
            | "write"
            | "delete"
            | "move"
            | "filechange"
            | "file change"
            | "apply patch"
            | "strreplace"
            | "str replace"
            | "multiedit"
            | "multi edit"
            | "notebookedit"
            | "notebook edit"
    ) {
        return true;
    }

    [
        "edit", "write", "patch", "replace", "create", "delete", "remove", "rename", "move",
    ]
    .iter()
    .any(|kw| name.contains(kw))
}

fn is_edit_tool_summary(summary: &str) -> bool {
    let Some(first) = summary.split_whitespace().next() else {
        return false;
    };
    let token = first.trim_end_matches(':');
    matches!(
        token,
        "edit"
            | "edited"
            | "editing"
            | "write"
            | "wrote"
            | "writing"
            | "create"
            | "created"
            | "creating"
            | "delete"
            | "deleted"
            | "deleting"
            | "remove"
            | "removed"
            | "move"
            | "moved"
            | "rename"
            | "renamed"
            | "patch"
            | "patched"
            | "update"
            | "updated"
            | "modify"
            | "modified"
    )
}

fn normalize_chat_path(path: &Path, normalized_cwd: &Path) -> Option<PathBuf> {
    if path.as_os_str().is_empty() {
        return None;
    }
    let cleaned = normalize_lexical_path(path);
    if cleaned.as_os_str().is_empty() {
        return None;
    }
    let relative = cleaned
        .strip_prefix(normalized_cwd)
        .map(Path::to_path_buf)
        .unwrap_or(cleaned);
    if relative.as_os_str().is_empty() || relative == Path::new(".") {
        return None;
    }
    Some(relative)
}

fn normalize_lexical_path(path: &Path) -> PathBuf {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ChatMessageRole;
    use crate::rewind::{ChangeKind, CodexCheckpoint, FileChange};

    fn tool(name: &str, summary: &str, status: ToolCallStatus, files: &[&str]) -> ToolCallInfo {
        ToolCallInfo {
            call_id: String::from("call"),
            name: name.to_owned(),
            summary: summary.to_owned(),
            output: None,
            status,
            touched_files: files.iter().map(PathBuf::from).collect(),
        }
    }

    fn message(tool_calls: Vec<ToolCallInfo>, checkpoint: Option<CodexCheckpoint>) -> ChatMessage {
        ChatMessage {
            id: 1,
            role: ChatMessageRole::Assistant,
            text: String::new(),
            thinking: String::new(),
            tool_calls,
            context_chips: Vec::new(),
            checkpoint,
            plan: None,
            is_streaming: false,
        }
    }

    #[test]
    fn distinguishes_file_edits_from_read_search_and_shell_tools() {
        assert!(
            tool(
                "Edit",
                "src/lib.rs",
                ToolCallStatus::Completed,
                &["src/lib.rs"]
            )
            .is_file_edit()
        );
        assert!(tool("Delete", "old.rs", ToolCallStatus::Completed, &["old.rs"]).is_file_edit());
        assert!(tool("Move", "a.rs -> b.rs", ToolCallStatus::Completed, &["b.rs"]).is_file_edit());
        assert!(
            tool(
                "fileChange",
                "fileChange",
                ToolCallStatus::Completed,
                &["README.md"]
            )
            .is_file_edit()
        );
        assert!(
            tool(
                "write to file",
                "app.rs",
                ToolCallStatus::Completed,
                &["app.rs"]
            )
            .is_file_edit()
        );
        assert!(
            tool(
                "",
                "Edit src/main.rs",
                ToolCallStatus::Completed,
                &["src/main.rs"]
            )
            .is_file_edit()
        );

        assert!(
            !tool(
                "Read",
                "src/lib.rs",
                ToolCallStatus::Completed,
                &["src/lib.rs"]
            )
            .is_file_edit()
        );
        assert!(!tool("Search", "edit", ToolCallStatus::Completed, &["src/lib.rs"]).is_file_edit());
        assert!(
            !tool(
                "Run",
                "cargo test",
                ToolCallStatus::Completed,
                &["src/lib.rs"]
            )
            .is_file_edit()
        );
        assert!(
            !tool(
                "commandExecution",
                "git diff",
                ToolCallStatus::Completed,
                &["src/lib.rs"]
            )
            .is_file_edit()
        );
        assert!(!tool("Edit", "empty", ToolCallStatus::Completed, &[]).is_file_edit());
    }

    #[test]
    fn collects_deduplicated_workspace_relative_edited_files_in_order() {
        let cwd = Path::new("/Users/dev/project");
        let m1 = message(
            vec![
                tool(
                    "Read",
                    "README.md",
                    ToolCallStatus::Completed,
                    &["README.md"],
                ),
                tool(
                    "Edit",
                    "src/main.rs",
                    ToolCallStatus::Completed,
                    &["/Users/dev/project/src/main.rs"],
                ),
                tool(
                    "Edit",
                    "failed.rs",
                    ToolCallStatus::Failed,
                    &["src/failed.rs"],
                ),
                tool(
                    "Edit",
                    "pending.rs",
                    ToolCallStatus::Pending,
                    &["src/pending.rs"],
                ),
                tool(
                    "Edit",
                    "src/lib.rs",
                    ToolCallStatus::Running,
                    &["./src/lib.rs"],
                ),
            ],
            None,
        );
        let m2 = message(
            vec![tool(
                "fileChange",
                "fileChange",
                ToolCallStatus::Completed,
                &["src/main.rs", "/Users/dev/project/Cargo.toml"],
            )],
            Some(CodexCheckpoint {
                thread_id: String::from("t1"),
                turn_id: String::from("turn1"),
                changes: vec![
                    FileChange {
                        path: PathBuf::from("/Users/dev/project/Cargo.toml"),
                        kind: ChangeKind::Update,
                        diff: String::new(),
                    },
                    FileChange {
                        path: PathBuf::from("/Users/dev/project/src/new.rs"),
                        kind: ChangeKind::Create,
                        diff: String::new(),
                    },
                ],
                untracked_tools: false,
            }),
        );

        let edited = collect_chat_edited_files([&m1, &m2], cwd);
        assert_eq!(
            edited,
            vec![
                PathBuf::from("src/main.rs"),
                PathBuf::from("src/lib.rs"),
                PathBuf::from("Cargo.toml"),
                PathBuf::from("src/new.rs"),
            ]
        );
    }
}
