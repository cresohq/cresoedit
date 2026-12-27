//! Decides which requests of an agent may be answered by voice.
//!
//! The list of what is harmless is the one behind the Auto approval mode
//! ([`PermissionRequest::is_safe_for_auto`]): reading, editing one file of the project, and
//! known build, test, and read commands. Live takes away deleting and moving files. Everything
//! that is not on the list needs a tap on the phone.

use std::path::Path;

use creso_agents::{PermissionOptionKind, PermissionRequest, is_safe_workspace_path};

use crate::speakable::is_spoken_in_full;

/// Longest text that is read out in full. A longer one has to be read on the screen.
const LONGEST_SPOKEN: usize = 100;

/// How a request may be answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnswerBy {
    /// A clear spoken yes or no is enough.
    Voice,
    /// Only the buttons on the phone.
    Tap,
}

/// Decides how `request` of an agent working in `project` may be answered.
#[must_use]
pub fn answer_by(request: &PermissionRequest, project: &Path) -> AnswerBy {
    let removes = |text: &str| {
        let text = text.to_ascii_lowercase();
        [
            "delete",
            "remove",
            "move",
            "rename",
            "+++ /dev/null",
            "unlink",
        ]
        .iter()
        .any(|word| text.contains(word))
    };
    let kind = request.tool_name.as_deref().unwrap_or_default();
    let can_allow_once = option_of(request, PermissionOptionKind::AllowOnce).is_some();
    let changes_file = request.command.is_none() && request.file_path.is_some();
    let risky = request.crosses_sandbox_boundary
        || request.mcp_server.is_some()
        || removes(kind)
        || removes(&request.title)
        || (changes_file && deletes_in_patch(&request.detail))
        || !request.is_safe_for_auto(project);
    if risky || !can_allow_once || !is_heard_in_full(request, project) {
        AnswerBy::Tap
    } else {
        AnswerBy::Voice
    }
}

/// Whether the spoken question tells all a yes would allow.
fn is_heard_in_full(request: &PermissionRequest, project: &Path) -> bool {
    let is_heard = |text: &str| {
        text.chars().count() <= LONGEST_SPOKEN && !text.contains('\n') && is_spoken_in_full(text)
    };
    match (&request.command, &request.file_path) {
        (Some(command), _) => is_heard(command),
        // Only its name is spoken, which is enough within the project.
        (None, Some(file)) => is_safe_workspace_path(file, project),
        (None, None) => is_heard(&request.title) && is_heard(&request.detail),
    }
}

/// Whether the preview of a file change also deletes or moves a file.
fn deletes_in_patch(detail: &str) -> bool {
    detail.lines().any(|line| {
        let line = line.trim_start().to_ascii_lowercase();
        [
            "*** delete file",
            "*** move to",
            "deleted file mode",
            "rename from",
            "+++ /dev/null",
        ]
        .iter()
        .any(|marker| line.starts_with(marker))
    })
}

/// ID of the option of this `kind`.
#[must_use]
pub fn option_of(request: &PermissionRequest, kind: PermissionOptionKind) -> Option<&str> {
    request
        .options
        .iter()
        .find(|option| option.kind == kind)
        .map(|option| option.option_id.as_str())
}

#[cfg(test)]
mod tests;
