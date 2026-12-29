//! Resolving merge conflicts in the editor: buttons and tints at every conflict block of a file
//! Git lists as conflicted, and agent proposals for single blocks.
//!
//! A file without conflicts costs one look at the Git status that is loaded anyway. Everything
//! else (the scan, blank rows, tints, buttons) exists only while an open file is listed as
//! conflicted. The state lives in the file's [`EditorSlot`]; the text itself is only changed
//! through the editor, so undo, autosave, and Git marks work as for any other edit.

mod agent;
mod bar;
mod blocks;
mod commands;
mod listed;
mod overlay;
mod prompt;
mod rows;
mod staging;

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use creso_agents::LocalSessionId;
use creso_core::merge_conflict::{ConflictScan, TextChange, resolve_conflict, scan_conflicts};
use creso_core::{DocumentId, MAX_CONFLICT_SCAN_BYTES, Rope};
use creso_kit::component::input::{InputEdit, LineDecorationCollection};
use creso_kit::{App, AppContext as _, Context, Entity, SharedString, Task, WeakEntity, Window};
use creso_ui_agents::editor::AppChats as _;

pub(crate) use self::agent::handle_result;
use self::bar::{BarAction, BarModel, BarPhase, ConflictBar};
use self::blocks::{BlockKey, Blocks, Phase, stale_note};
pub(crate) use self::commands::{
    accept_both, accept_current, accept_from_editor, accept_incoming, next_conflict, open_conflict,
    previous_conflict, reject_from_editor, resolve_all_with_agent, resolve_with_agent,
    with_actions,
};
use self::listed::{MergePoint, RepoFile};
use self::overlay::DrawnBlock;
pub(crate) use self::overlay::render_overlay;
use self::rows::{BlockRows, TintedRows, bar_rows};
pub(crate) use self::staging::saved;
use super::editor_spacers::{SpacerLayer, SpacerRows};
use super::{CresoWorkspace, EditorSlot};
use crate::agent_registry::AgentRegistry;
use crate::inline_edit::target::slice;

type WorkspaceCx<'a> = Context<'a, CresoWorkspace>;

/// Pause in the edits before the text is scanned again. Until then the blocks follow the edits.
const SCAN_DEBOUNCE: Duration = Duration::from_millis(60);

/// The conflicts of one open file, kept in its editor's slot.
pub(crate) struct FileConflicts {
    workspace: WeakEntity<CresoWorkspace>,
    doc_id: DocumentId,
    file: RepoFile,
    blocks: Blocks,
    /// The running scan. Replacing it stops the one before.
    scan: Option<Task<()>>,
    /// Counts the changes of the text, so a scan of an older one is not used.
    version: u64,
    /// Whether the text was scanned at least once.
    scanned: bool,
    /// The last conflict was resolved with a button or an accepted proposal: the next save
    /// stages the file.
    armed: bool,
    /// The text right after that, to arm the file again when an undo is redone.
    resolved_text: Option<Rope>,
    /// Where the merge was when we staged the file. Git does not list it any more then, but an
    /// undo still brings its conflicts back.
    staged_at: Option<MergePoint>,
    /// Display name of the agent the last request went to.
    agent: SharedString,
    bars: HashMap<BlockKey, Entity<ConflictBar>>,
    /// What the overlay draws.
    drawn: Rc<[DrawnBlock]>,
    /// Whether the bars use short labels.
    narrow: Rc<Cell<bool>>,
    tint: TintedRows,
    decorations: LineDecorationCollection,
    /// Editor line height and UI scale the blank rows were counted for.
    metrics: Metrics,
}

/// What the number of blank rows for a bar depends on.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Metrics {
    line_height: f32,
    ui_scale: f32,
}

/// A new editor for `doc_id` was made.
pub(super) fn attach(
    ws: &mut CresoWorkspace,
    doc_id: DocumentId,
    window: &Window,
    cx: &mut WorkspaceCx<'_>,
) {
    if listed::any_conflicts(ws) {
        sync_document(ws, doc_id, window, cx);
    }
}

/// The Git status was loaded, or a document got another path: shows or removes the buttons of
/// every open file whose conflict state changed.
pub(super) fn sync_listed(ws: &mut CresoWorkspace, window: &Window, cx: &mut WorkspaceCx<'_>) {
    if !listed::any_conflicts(ws) && ws.editors.values().all(|slot| slot.conflicts.is_none()) {
        return;
    }
    let open: Vec<DocumentId> = ws.editors.keys().copied().collect();
    for doc_id in open {
        sync_document(ws, doc_id, window, cx);
    }
}

fn sync_document(
    ws: &mut CresoWorkspace,
    doc_id: DocumentId,
    window: &Window,
    cx: &mut WorkspaceCx<'_>,
) {
    let listed = listed::conflicted_file(ws, doc_id);
    let shown = ws
        .editors
        .get(&doc_id)
        .and_then(|slot| slot.conflicts.as_ref());
    let keep = match (shown, &listed) {
        (None, None) => return,
        (None, Some(_)) => false,
        (Some(conflicts), Some(file)) => conflicts.file == *file,
        (Some(conflicts), None) => {
            conflicts.staged_at.is_some()
                && conflicts.staged_at == listed::merge_point(ws, &conflicts.file.root)
                && ws
                    .tabs
                    .document(doc_id)
                    .is_some_and(|doc| conflicts.file.is_open_as(doc))
        }
    };
    if keep {
        return;
    }
    // An estimate until the editor is laid out.
    let metrics = Metrics {
        line_height: ws.config.font_size * ws.config.ui_scale * 1.5,
        ui_scale: ws.config.ui_scale,
    };
    let Some(slot) = ws.editors.get_mut(&doc_id) else {
        return;
    };
    discard(slot, cx);
    if let Some(file) = listed {
        let decorations = slot.state.update(cx, |state, cx| {
            state.create_line_decorations_collection(Rc::new(TintedRows::default()), cx)
        });
        slot.conflicts = Some(Box::new(FileConflicts {
            workspace: cx.weak_entity(),
            doc_id,
            file,
            blocks: Blocks::default(),
            scan: None,
            version: 0,
            scanned: false,
            armed: false,
            resolved_text: None,
            staged_at: None,
            agent: SharedString::default(),
            bars: HashMap::new(),
            drawn: Rc::default(),
            narrow: Rc::default(),
            tint: TintedRows::default(),
            decorations,
            metrics,
        }));
        start_scan(ws, doc_id, Duration::ZERO, window, cx);
    }
}

/// Removes everything the conflicts of a file added to its editor and stops their requests.
/// Also called when the tab closes.
pub(super) fn discard(slot: &mut EditorSlot, cx: &mut App) {
    let Some(conflicts) = slot.conflicts.take() else {
        return;
    };
    stop_sessions(conflicts.blocks.sessions(), cx);
    conflicts.decorations.dispose(cx);
    slot.spacers
        .set(SpacerLayer::Conflicts, Vec::new(), &slot.state, cx);
    slot.state.update(cx, |_, cx| cx.notify());
}

fn stop_sessions(sessions: impl IntoIterator<Item = LocalSessionId>, cx: &mut App) {
    for session in sessions {
        AgentRegistry::discard_ephemeral_session(session, &mut cx.chats());
    }
}

/// Moves the blocks with the editor's edits, so buttons and tints stay in place until the next
/// scan.
pub(super) fn follow_edits(slot: &mut EditorSlot, edits: &[(InputEdit, Rope)], cx: &mut App) {
    let Some(conflicts) = slot.conflicts.as_mut() else {
        return;
    };
    conflicts.version += 1;
    let mut stopped = Vec::new();
    for (edit, _) in edits {
        stopped.extend(conflicts.blocks.follow(TextChange {
            start: edit.start_byte,
            old_end: edit.old_end_byte,
            new_end: edit.new_end_byte,
        }));
    }
    stop_sessions(stopped, cx);
    refresh_view(slot, cx);
}

/// The text of `doc_id` changed through an edit.
pub(super) fn text_edited(
    ws: &mut CresoWorkspace,
    doc_id: DocumentId,
    window: &Window,
    cx: &mut WorkspaceCx<'_>,
) {
    if ws
        .editors
        .get(&doc_id)
        .is_some_and(|slot| slot.conflicts.is_some())
    {
        start_scan(ws, doc_id, SCAN_DEBOUNCE, window, cx);
        // An edit may have stopped a request others wait for.
        agent::start_waiting(ws, doc_id, cx);
    }
}

/// The text of `doc_id` was replaced without edit events (reloaded from disk).
pub(super) fn text_replaced(
    ws: &mut CresoWorkspace,
    doc_id: DocumentId,
    window: &Window,
    cx: &mut WorkspaceCx<'_>,
) {
    if let Some(conflicts) = ws
        .editors
        .get_mut(&doc_id)
        .and_then(|slot| slot.conflicts.as_mut())
    {
        conflicts.version += 1;
        conflicts.armed = false;
        conflicts.resolved_text = None;
        start_scan(ws, doc_id, Duration::ZERO, window, cx);
    }
}

/// Looks for the conflicts of `doc_id` in the background, after `delay`.
fn start_scan(
    ws: &mut CresoWorkspace,
    doc_id: DocumentId,
    delay: Duration,
    window: &Window,
    cx: &mut WorkspaceCx<'_>,
) {
    let Some(slot) = ws.editors.get_mut(&doc_id) else {
        return;
    };
    let text = slot.state.read(cx).text().clone();
    let Some(conflicts) = slot.conflicts.as_mut() else {
        return;
    };
    if text.len() > MAX_CONFLICT_SCAN_BYTES {
        // Too large to scan on every change: the file stays without buttons.
        conflicts.scan = None;
        conflicts.armed = false;
        let stopped = conflicts.blocks.adopt(ConflictScan::default(), |_| None);
        stop_sessions(stopped, cx);
        refresh_view(slot, cx);
        return;
    }
    let version = conflicts.version;
    let resolved_text = conflicts.resolved_text.clone();
    conflicts.scan = Some(cx.spawn_in(window, async move |this, cx| {
        if !delay.is_zero() {
            cx.background_executor().timer(delay).await;
        }
        let (scan, resolved_again) = cx
            .background_executor()
            .spawn(async move {
                let scan = scan_conflicts(&text.to_string());
                let again = scan.is_resolved() && resolved_text.is_some_and(|old| old == text);
                (scan, again)
            })
            .await;
        let _ = this.update_in(cx, |ws, window, cx| {
            apply_scan(ws, doc_id, version, scan, resolved_again, window, cx);
        });
    }));
}

fn apply_scan(
    ws: &mut CresoWorkspace,
    doc_id: DocumentId,
    version: u64,
    scan: ConflictScan,
    resolved_again: bool,
    window: &mut Window,
    cx: &mut WorkspaceCx<'_>,
) {
    let Some(slot) = ws.editors.get_mut(&doc_id) else {
        return;
    };
    let Some(conflicts) = slot
        .conflicts
        .as_mut()
        .filter(|conflicts| conflicts.version == version)
    else {
        // The text changed since; its own scan follows.
        return;
    };
    if !scan.is_resolved() {
        conflicts.armed = false;
    } else if resolved_again {
        conflicts.armed = true;
    }
    let stopped = {
        let text = slot.state.read(cx).text();
        conflicts.blocks.adopt(scan, |range| slice(text, range))
    };
    conflicts.scanned = true;
    stop_sessions(stopped, cx);
    refresh_view(slot, cx);
    agent::start_waiting(ws, doc_id, cx);
    commands::show_requested(ws, doc_id, window, cx);
}

/// The editor's font size or the UI scale changed: counts the blank rows of the bars again.
fn resized(ws: &mut CresoWorkspace, doc_id: DocumentId, cx: &mut WorkspaceCx<'_>) {
    let ui_scale = ws.config.ui_scale;
    if let Some(slot) = ws.editors.get_mut(&doc_id)
        && let Some(conflicts) = slot.conflicts.as_mut()
    {
        conflicts.metrics.ui_scale = ui_scale;
        refresh_view(slot, cx);
    }
}

/// How many conflicts of an editor have buttons.
#[cfg(test)]
pub(crate) fn shown_for_perf(slot: &EditorSlot) -> usize {
    slot.conflicts
        .as_ref()
        .map_or(0, |conflicts| conflicts.drawn.len())
}

/// Pushes the state of the blocks to the bars, blank rows, and tints. Only what changed since the
/// last call reaches the editor.
fn refresh_view(slot: &mut EditorSlot, cx: &mut App) {
    let editor = slot.state.clone();
    let Some(conflicts) = slot.conflicts.as_mut() else {
        return;
    };
    if let Some(line_height) = editor.read(cx).line_height() {
        conflicts.metrics.line_height = line_height.into();
    }
    let metrics = conflicts.metrics;
    let text = editor.read(cx).text().clone();
    let mut drawn = Vec::with_capacity(conflicts.blocks.len());
    let mut tint = TintedRows::default();
    let mut spacers = Vec::new();
    let mut bars = HashMap::with_capacity(conflicts.blocks.len());
    for block in conflicts.blocks.iter() {
        let rows = BlockRows::new(&text, &block.conflict);
        let (phase, added) = match &block.phase {
            Phase::Open => (BarPhase::Choices, None),
            Phase::Queued => (BarPhase::Queued, None),
            Phase::Working { .. } => (BarPhase::Working, None),
            Phase::Proposal(proposal) => (
                BarPhase::Proposal(proposal.added.len()),
                Some(proposal.added.clone()),
            ),
        };
        let model = BarModel {
            phase,
            agent: conflicts.agent.clone(),
            note: block.note.clone(),
        };
        let bar_rows = bar_rows(metrics, model.note.is_some());
        let bar = if let Some(bar) = conflicts.bars.remove(&block.key) {
            bar.update(cx, |bar, cx| bar.set_model(model, cx));
            bar
        } else {
            let workspace = conflicts.workspace.clone();
            let (doc_id, narrow) = (conflicts.doc_id, conflicts.narrow.clone());
            cx.new(|_| ConflictBar::new(workspace, doc_id, block.key, model, narrow))
        };
        bars.insert(block.key, bar.clone());
        tint.push(&rows, added.is_some());
        spacers.push(SpacerRows {
            row: rows.first,
            rows: bar_rows,
            above: true,
        });
        if let Some(added) = &added {
            spacers.push(SpacerRows {
                row: rows.last,
                rows: added.len(),
                above: false,
            });
        }
        drawn.push(DrawnBlock {
            first_row: rows.first,
            last_row: rows.last,
            bar_rows,
            bar,
            added,
        });
    }
    conflicts.bars = bars;
    if conflicts.tint != tint {
        conflicts.tint = tint.clone();
        conflicts.decorations.set_provider(Rc::new(tint), cx);
    }
    if *conflicts.drawn != *drawn {
        conflicts.drawn = drawn.into();
        // The pane draws the overlay and follows its editor.
        editor.update(cx, |_, cx| cx.notify());
    }
    slot.spacers
        .set(SpacerLayer::Conflicts, spacers, &editor, cx);
}

fn run_bar_action(
    ws: &mut CresoWorkspace,
    doc_id: DocumentId,
    key: BlockKey,
    action: BarAction,
    window: &mut Window,
    cx: &mut WorkspaceCx<'_>,
) {
    match action {
        BarAction::Accept(choice) => {
            replace_block(ws, doc_id, key, window, cx, |text| {
                resolve_conflict(text, choice)
            });
        }
        BarAction::Resolve => agent::resolve(ws, doc_id, key, cx),
        BarAction::AcceptProposal => accept_proposal(ws, doc_id, key, window, cx),
        BarAction::Cancel | BarAction::RejectProposal | BarAction::DismissNote => {
            reopen(ws, doc_id, key, cx);
            agent::start_waiting(ws, doc_id, cx);
        }
    }
}

/// Back to the buttons of a block, without its request, proposal, or note.
fn reopen(ws: &mut CresoWorkspace, doc_id: DocumentId, key: BlockKey, cx: &mut WorkspaceCx<'_>) {
    let Some(slot) = ws.editors.get_mut(&doc_id) else {
        return;
    };
    let stopped = slot
        .conflicts
        .as_mut()
        .and_then(|conflicts| conflicts.blocks.get_mut(key))
        .and_then(|block| block.reopen(None));
    stop_sessions(stopped, cx);
    refresh_view(slot, cx);
}

fn accept_proposal(
    ws: &mut CresoWorkspace,
    doc_id: DocumentId,
    key: BlockKey,
    window: &mut Window,
    cx: &mut WorkspaceCx<'_>,
) {
    let proposal = ws
        .editors
        .get(&doc_id)
        .and_then(|slot| slot.conflicts.as_ref())
        .and_then(|conflicts| conflicts.blocks.get(key))
        .and_then(|block| match &block.phase {
            Phase::Proposal(proposal) => Some(proposal.clone()),
            Phase::Open | Phase::Queued | Phase::Working { .. } => None,
        });
    if let Some(proposal) = proposal {
        replace_block(ws, doc_id, key, window, cx, |text| {
            (*text == *proposal.snapshot).then(|| proposal.replacement.clone())
        });
    }
}

/// Whether `doc_id` can be edited; tells the user when it cannot.
fn require_editable(ws: &mut CresoWorkspace, doc_id: DocumentId, cx: &mut WorkspaceCx<'_>) -> bool {
    let editable = ws
        .editors
        .get(&doc_id)
        .is_some_and(|slot| slot.state.read(cx).is_editable());
    if !editable {
        ws.set_error(tr!("git.merge_conflicts.this_file_is_read_only"));
        cx.notify();
    }
    editable
}

/// Puts `replacement` of the block's current text in its place, as one undo step. Changes nothing
/// when it gives `None` because the text is not the expected block any more.
fn replace_block(
    ws: &mut CresoWorkspace,
    doc_id: DocumentId,
    key: BlockKey,
    window: &mut Window,
    cx: &mut WorkspaceCx<'_>,
    replacement: impl FnOnce(&str) -> Option<String>,
) {
    if !require_editable(ws, doc_id, cx) {
        return;
    }
    let Some(slot) = ws.editors.get_mut(&doc_id) else {
        return;
    };
    let editor = slot.state.clone();
    let Some(conflicts) = slot.conflicts.as_mut() else {
        return;
    };
    let Some(block) = conflicts.blocks.get_mut(key) else {
        return;
    };
    let range = block.conflict.range.clone();
    let new_text = slice(editor.read(cx).text(), range.clone())
        .as_deref()
        .and_then(replacement);
    let Some(new_text) = new_text else {
        let stopped = block.reopen(Some(stale_note()));
        stop_sessions(stopped, cx);
        refresh_view(slot, cx);
        return;
    };
    let session = conflicts
        .blocks
        .remove(key)
        .and_then(|block| block.session());
    let last = conflicts.blocks.is_empty() && !conflicts.blocks.damaged;
    stop_sessions(session, cx);
    editor.update(cx, |state, cx| {
        state.apply_edits(&[(range.clone(), new_text)], window, cx);
        state.set_selected_range(range.start..range.start, cx);
        state.focus(window, cx);
    });
    conflicts.version += 1;
    conflicts.armed = last;
    if last {
        conflicts.resolved_text = Some(editor.read(cx).text().clone());
    }
}
