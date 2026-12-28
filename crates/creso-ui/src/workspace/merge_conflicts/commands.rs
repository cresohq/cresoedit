//! The conflict commands of the palette and the keyboard, and opening a conflicted file from the
//! Git panel.

use std::path::Path;

use creso_core::DocumentId;
use creso_core::merge_conflict::ConflictChoice;
use creso_kit::component::input::{EditorState, RopeExt as _};
use creso_kit::{App, Context, Div, Focusable as _, InteractiveElement as _, Window};

use super::bar::BarAction;
use super::blocks::{Block, BlockKey, Blocks, Phase};
use super::{FileConflicts, WorkspaceCx, agent, run_bar_action};
use crate::actions::{
    AcceptBothConflictSides, AcceptCurrentConflictSide, AcceptIncomingConflictSide, NextConflict,
    PreviousConflict, ResolveAllConflictsWithAgent, ResolveConflictWithAgent,
};
use crate::workspace::documents::PreviewCaret;
use crate::workspace::{CresoWorkspace, ImageViewMode, custom_editor, navigation};

const NO_CONFLICTS: creso_i18n::Key = tr_key!("git.commands.this_file_has_no_merge_conflicts");
const NOT_IN_CONFLICT: creso_i18n::Key = tr_key!("git.commands.put_the_cursor_into_a_merge");

pub(crate) fn with_actions(root: Div, cx: &Context<'_, CresoWorkspace>) -> Div {
    root.on_action(cx.listener(|ws, _: &NextConflict, window, cx| next_conflict(ws, window, cx)))
        .on_action(cx.listener(|ws, _: &PreviousConflict, window, cx| {
            previous_conflict(ws, window, cx);
        }))
        .on_action(
            cx.listener(|ws, _: &AcceptCurrentConflictSide, window, cx| {
                accept_current(ws, window, cx);
            }),
        )
        .on_action(
            cx.listener(|ws, _: &AcceptIncomingConflictSide, window, cx| {
                accept_incoming(ws, window, cx);
            }),
        )
        .on_action(cx.listener(|ws, _: &AcceptBothConflictSides, window, cx| {
            accept_both(ws, window, cx);
        }))
        .on_action(cx.listener(|ws, _: &ResolveConflictWithAgent, window, cx| {
            resolve_with_agent(ws, window, cx);
        }))
        .on_action(
            cx.listener(|ws, _: &ResolveAllConflictsWithAgent, window, cx| {
                resolve_all_with_agent(ws, window, cx);
            }),
        )
}

pub(crate) fn next_conflict(
    ws: &mut CresoWorkspace,
    window: &mut Window,
    cx: &mut WorkspaceCx<'_>,
) {
    go_to(ws, window, cx, Blocks::next);
}

pub(crate) fn previous_conflict(
    ws: &mut CresoWorkspace,
    window: &mut Window,
    cx: &mut WorkspaceCx<'_>,
) {
    go_to(ws, window, cx, Blocks::previous);
}

pub(crate) fn accept_current(
    ws: &mut CresoWorkspace,
    window: &mut Window,
    cx: &mut WorkspaceCx<'_>,
) {
    run_at_cursor(ws, BarAction::Accept(ConflictChoice::Current), window, cx);
}

pub(crate) fn accept_incoming(
    ws: &mut CresoWorkspace,
    window: &mut Window,
    cx: &mut WorkspaceCx<'_>,
) {
    run_at_cursor(ws, BarAction::Accept(ConflictChoice::Incoming), window, cx);
}

pub(crate) fn accept_both(ws: &mut CresoWorkspace, window: &mut Window, cx: &mut WorkspaceCx<'_>) {
    run_at_cursor(ws, BarAction::Accept(ConflictChoice::Both), window, cx);
}

pub(crate) fn resolve_with_agent(
    ws: &mut CresoWorkspace,
    window: &mut Window,
    cx: &mut WorkspaceCx<'_>,
) {
    run_at_cursor(ws, BarAction::Resolve, window, cx);
}

pub(crate) fn resolve_all_with_agent(
    ws: &mut CresoWorkspace,
    _: &mut Window,
    cx: &mut WorkspaceCx<'_>,
) {
    match conflicts_in_focused_file(ws) {
        Some((doc_id, _)) => {
            agent::resolve_all(ws, doc_id, cx);
        }
        None => tell(ws, NO_CONFLICTS.text(), cx),
    }
}

/// The focused file and its conflicts, if it has any left.
fn conflicts_in_focused_file(ws: &CresoWorkspace) -> Option<(DocumentId, &FileConflicts)> {
    let doc_id = ws.active_focused_doc_id()?;
    let conflicts = ws.editors.get(&doc_id)?.conflicts.as_deref()?;
    (!conflicts.blocks.is_empty()).then_some((doc_id, conflicts))
}

fn tell(ws: &mut CresoWorkspace, message: &str, cx: &mut WorkspaceCx<'_>) {
    ws.set_info(message);
    cx.notify();
}

fn cursor(ws: &CresoWorkspace, doc_id: DocumentId, cx: &App) -> usize {
    ws.editors
        .get(&doc_id)
        .map_or(0, |slot| slot.state.read(cx).cursor())
}

fn run_at_cursor(
    ws: &mut CresoWorkspace,
    action: BarAction,
    window: &mut Window,
    cx: &mut WorkspaceCx<'_>,
) {
    let Some((doc_id, conflicts)) = conflicts_in_focused_file(ws) else {
        tell(ws, NO_CONFLICTS.text(), cx);
        return;
    };
    let key = conflicts
        .blocks
        .at(cursor(ws, doc_id, cx))
        .map(|block| block.key);
    match key {
        Some(key) => run_bar_action(ws, doc_id, key, action, window, cx),
        None => tell(ws, NOT_IN_CONFLICT.text(), cx),
    }
}

fn go_to(
    ws: &mut CresoWorkspace,
    window: &mut Window,
    cx: &mut WorkspaceCx<'_>,
    pick: impl FnOnce(&Blocks, usize) -> Option<&Block>,
) {
    let Some((doc_id, conflicts)) = conflicts_in_focused_file(ws) else {
        tell(ws, NO_CONFLICTS.text(), cx);
        return;
    };
    let target =
        pick(&conflicts.blocks, cursor(ws, doc_id, cx)).map(|block| block.conflict.range.start);
    if let Some(offset) = target {
        jump(ws, doc_id, offset, window, cx);
    }
}

fn jump(
    ws: &mut CresoWorkspace,
    doc_id: DocumentId,
    offset: usize,
    window: &mut Window,
    cx: &mut WorkspaceCx<'_>,
) {
    let Some(position) = ws.editors.get(&doc_id).map(|slot| {
        let editor: &EditorState = slot.state.read(cx);
        editor.text().offset_to_position(offset)
    }) else {
        return;
    };
    navigation::record_jump_origin(ws, cx);
    ws.apply_preview_cursor(doc_id, Some(PreviewCaret::from(position)), true, window, cx);
}

/// Opens the conflicted file `rel_path` in the editor and shows its first conflict.
pub(crate) fn open_conflict(
    ws: &mut CresoWorkspace,
    repo_root: &Path,
    rel_path: &str,
    window: &Window,
    cx: &mut WorkspaceCx<'_>,
) {
    let path = repo_root.join(rel_path);
    ws.git.conflict_to_show = Some(path.clone());
    ws.open_git_file_in_editor(repo_root, rel_path, window, cx);
    // A file that is open already may be scanned already. Later than the focus it gets now.
    cx.defer_in(window, move |ws, window, cx| {
        if let Some(doc_id) = ws.tabs.document_id_for_path(&path) {
            show_requested(ws, doc_id, window, cx);
        }
    });
}

/// Shows the first conflict of `doc_id` if the Git panel asked for this file and it was scanned.
pub(super) fn show_requested(
    ws: &mut CresoWorkspace,
    doc_id: DocumentId,
    window: &mut Window,
    cx: &mut WorkspaceCx<'_>,
) {
    let Some(path) = &ws.git.conflict_to_show else {
        return;
    };
    let requested = ws
        .tabs
        .document(doc_id)
        .is_some_and(|doc| doc.refers_to(path));
    let Some(conflicts) = ws
        .editors
        .get(&doc_id)
        .and_then(|slot| slot.conflicts.as_deref())
        .filter(|conflicts| requested && conflicts.scanned)
    else {
        return;
    };
    let inside = conflicts.blocks.at(cursor(ws, doc_id, cx)).is_some();
    let first = conflicts
        .blocks
        .iter()
        .next()
        .map(|block| block.conflict.range.start);
    ws.git.conflict_to_show = None;
    let Some(first) = first else {
        return;
    };
    show_text(ws, doc_id, window, cx);
    if !inside {
        jump(ws, doc_id, first, window, cx);
    }
}

/// Switches a file shown in another view (a table, a rendered image) to its text.
fn show_text(
    ws: &mut CresoWorkspace,
    doc_id: DocumentId,
    window: &mut Window,
    cx: &mut WorkspaceCx<'_>,
) {
    if custom_editor::text_tabs::shown(ws, doc_id) {
        custom_editor::text_tabs::request_text(ws, doc_id, window, cx);
    } else if ws.image_viewers.contains_key(&doc_id) {
        ws.set_image_view_mode(doc_id, ImageViewMode::Code, window, cx);
    }
}

/// `⌘⏎` (`Ctrl+Enter`) in the editor: accepts the proposal around the cursor. Returns whether
/// there was one.
pub(crate) fn accept_from_editor(
    ws: &mut CresoWorkspace,
    doc_id: DocumentId,
    window: &mut Window,
    cx: &mut WorkspaceCx<'_>,
) -> bool {
    run_on_proposal(ws, doc_id, BarAction::AcceptProposal, window, cx)
}

/// `Esc` in the editor: rejects the proposal around the cursor. Returns whether there was one.
pub(crate) fn reject_from_editor(
    ws: &mut CresoWorkspace,
    doc_id: DocumentId,
    window: &mut Window,
    cx: &mut WorkspaceCx<'_>,
) -> bool {
    run_on_proposal(ws, doc_id, BarAction::RejectProposal, window, cx)
}

fn run_on_proposal(
    ws: &mut CresoWorkspace,
    doc_id: DocumentId,
    action: BarAction,
    window: &mut Window,
    cx: &mut WorkspaceCx<'_>,
) -> bool {
    let Some(key) = proposal_at_cursor(ws, doc_id, window, cx) else {
        return false;
    };
    run_bar_action(ws, doc_id, key, action, window, cx);
    true
}

fn proposal_at_cursor(
    ws: &CresoWorkspace,
    doc_id: DocumentId,
    window: &Window,
    cx: &App,
) -> Option<BlockKey> {
    let slot = ws.editors.get(&doc_id)?;
    let conflicts = slot.conflicts.as_ref()?;
    let editor = slot.state.read(cx);
    if !editor.focus_handle(cx).is_focused(window) {
        return None;
    }
    conflicts
        .blocks
        .at(editor.cursor())
        .filter(|block| matches!(block.phase, Phase::Proposal(_)))
        .map(|block| block.key)
}
