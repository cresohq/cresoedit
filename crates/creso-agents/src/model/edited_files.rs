use std::collections::HashSet;
use std::ffi::OsString;
use std::path::{Component, Path, PathBuf, Prefix, PrefixComponent};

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
/// to the same entry. On Windows a canonical `\\?\C:\` folder and an agent's `c:/` path count as
/// the same drive. Preserves the order in which files were first edited and ignores failed or
/// not-yet-started tool calls.
#[must_use]
pub fn collect_chat_edited_files<'a>(
    messages: impl IntoIterator<Item = &'a ChatMessage>,
    cwd: &Path,
) -> Vec<PathBuf> {
    let normalized_cwd = normalize_lexical_path(cwd);
    // Agents edit the same files again and again. A path spelled like an earlier one is skipped
    // before the costly steps, because the chat calls this for every frame of an answer.
    let mut spelled = HashSet::new();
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
            ) || call
                .touched_files
                .iter()
                .all(|path| spelled.contains(path.as_os_str()))
                || !call.is_file_edit()
            {
                continue;
            }
            for path in &call.touched_files {
                if spelled.insert(path.as_os_str()) {
                    push_path(path);
                }
            }
        }
        if let Some(checkpoint) = &message.checkpoint {
            for path in checkpoint.changed_paths() {
                if spelled.insert(path.as_os_str()) {
                    push_path(path);
                }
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
            Component::Prefix(prefix) => out.push(plain_prefix(prefix)),
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// A Windows path prefix without the verbatim `\\?\` form canonical paths use, with an uppercase
/// drive letter, so `\\?\C:\repo` and `c:/repo` share a prefix.
fn plain_prefix(prefix: PrefixComponent<'_>) -> OsString {
    match prefix.kind() {
        Prefix::Disk(letter) | Prefix::VerbatimDisk(letter) => {
            OsString::from(format!("{}:", char::from(letter.to_ascii_uppercase())))
        }
        Prefix::VerbatimUNC(server, share) => {
            let mut unc = OsString::from(r"\\");
            unc.push(server);
            unc.push("\\");
            unc.push(share);
            unc
        }
        Prefix::Verbatim(_) | Prefix::DeviceNS(_) | Prefix::UNC(..) => {
            prefix.as_os_str().to_owned()
        }
    }
}

#[cfg(test)]
mod tests;
