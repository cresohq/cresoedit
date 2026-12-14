//! Keeps open image edits when the add-on inventory changes.
//!
//! Every add-on change (refresh, install, toggle, a change in another window) loads a new
//! inventory. An edit whose tool is unchanged keeps going with the tool it started with. When
//! its tool changed or was removed, an edit with unsaved work is only discarded after asking.

use std::path::Path;
use std::sync::Arc;

use creso_core::DocumentId;
use creso_extensions::addons::AddonManifest;
use gpui_kit::{Context, PromptLevel, Window};

use super::CresoWorkspace;

/// What happens to an open image edit after the inventory changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EditFate {
    Keep,
    /// Nothing to save yet (still preparing, or an annotation without marks): the edit closes
    /// without asking.
    Discard,
    /// The edit holds unsaved work and its tool changed: the user decides.
    Ask,
}

/// The state of one edit that decides its fate when its tool changed.
#[derive(Debug, Clone, Copy)]
struct EditStatus {
    /// "Save Copy…" has something to save: marks, a crop selection, or resize settings.
    pending: bool,
    exporting: bool,
    /// The user already chose to keep this edit after an earlier tool change.
    kept: bool,
}

/// `tool_unchanged`: the tool the edit started with is still enabled with the same package.
const fn fate(tool_unchanged: bool, status: EditStatus) -> EditFate {
    if tool_unchanged || status.kept || status.exporting {
        // A running export keeps the tool it started with; if it is cancelled or fails, the
        // edit stays open and the next inventory change decides again.
        EditFate::Keep
    } else if status.pending {
        EditFate::Ask
    } else {
        EditFate::Discard
    }
}

/// Whether the package `used` is still among the enabled image tools.
fn tool_unchanged<'a>(
    used: &AddonManifest,
    active: impl IntoIterator<Item = &'a AddonManifest>,
) -> bool {
    active.into_iter().any(|manifest| manifest == used)
}

/// An edit the user is asked about.
struct Question {
    doc_id: DocumentId,
    token: Arc<()>,
    tool: String,
    file: String,
}

/// Runs after a new inventory was loaded: keeps edits of unchanged tools, and asks before
/// discarding unsaved work whose tool changed or was removed.
pub(crate) fn reconcile_image_edits(
    ws: &mut CresoWorkspace,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let active: Vec<&AddonManifest> = ws
        .extensions
        .image_tools()
        .map(|(_, manifest)| manifest)
        .collect();
    // On Linux a new prompt replaces an open one, which would cancel the question the user is
    // answering. Without asking, changed edits stay open until a later change can ask.
    let can_ask = !window.has_active_prompt();
    let mut questions = Vec::new();
    for (&doc_id, viewer) in &mut ws.image_viewers {
        let Some(edit) = viewer.edit.as_mut() else {
            continue;
        };
        let unchanged = tool_unchanged(&edit.tool, active.iter().copied());
        let status = EditStatus {
            pending: edit.operation(cx).is_some(),
            exporting: edit.exporting,
            kept: edit.kept_after_tool_change,
        };
        match fate(unchanged, status) {
            EditFate::Keep => {}
            EditFate::Ask if !can_ask => {}
            EditFate::Discard => viewer.edit = None,
            EditFate::Ask => {
                // Asked once: a later reload while the question is open does not ask again.
                edit.kept_after_tool_change = true;
                questions.push(Question {
                    doc_id,
                    token: Arc::clone(&edit.token),
                    tool: edit.tool.name.clone(),
                    file: file_name(ws.tabs.document(doc_id).and_then(|doc| doc.path())),
                });
            }
        }
    }
    if questions.is_empty() {
        return;
    }
    ask_discard_image_edits(questions, window, cx);
}

fn ask_discard_image_edits(
    questions: Vec<Question>,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let detail = question_detail(
        questions.iter().map(|question| question.tool.as_str()),
        questions.iter().map(|question| question.file.as_str()),
    );
    let answer = window.prompt(
        PromptLevel::Warning,
        "Discard unsaved image edits?",
        Some(&detail),
        &["Keep Editing", "Discard"],
        cx,
    );
    cx.spawn_in(window, async move |this, cx| {
        if !matches!(answer.await, Ok(1)) {
            return;
        }
        let _ = this.update(cx, |ws, cx| {
            for question in &questions {
                if ws
                    .active_image_edit(question.doc_id, &question.token)
                    .is_some()
                {
                    ws.cancel_image_edit(question.doc_id, cx);
                }
            }
        });
    })
    .detach();
}

fn file_name(path: Option<&Path>) -> String {
    path.and_then(Path::file_name).map_or_else(
        || "an image".to_owned(),
        |name| name.to_string_lossy().into_owned(),
    )
}

/// Names the changed tools and the affected files, each once.
fn question_detail<'a>(
    tools: impl IntoIterator<Item = &'a str>,
    files: impl IntoIterator<Item = &'a str>,
) -> String {
    let tools = unique_list(tools);
    let files = unique_list(files);
    format!(
        "{tools} changed or was removed. Unsaved edits in {files} are lost when you discard \
         them. Keep editing to save a copy with the previous version first."
    )
}

fn unique_list<'a>(items: impl IntoIterator<Item = &'a str>) -> String {
    let mut unique: Vec<&str> = Vec::new();
    for item in items {
        if !unique.contains(&item) {
            unique.push(item);
        }
    }
    unique.join(", ")
}

#[cfg(test)]
mod tests;
