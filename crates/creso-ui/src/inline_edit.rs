//! Edit with Agent: rewrite the selection (or the cursor's line) from a typed instruction and
//! show the agent's proposal as an inline diff to accept or reject.
//!
//! Nothing runs until the command is used: the prompt field, its blank rows in the editor, and
//! the agent session exist only while an inline edit is open. The agent is a hidden oneshot
//! session (like AI commit messages) that refuses every tool, and only the target range of the
//! open buffer is ever changed.

mod decorations;
pub(crate) mod diff;
mod overlay;
pub(crate) mod prompt;
mod request;
pub(crate) mod target;
pub(crate) mod view;

use std::rc::Rc;

use creso_agents::{LocalSessionId, ProviderId};
use creso_core::DocumentId;
use creso_kit::component::input::{EditorState, InputEdit, LineDecorationCollection, Rope};
use creso_kit::{
    App, AppContext as _, Context, Entity, Focusable as _, SharedString, Subscription, Window,
};
use creso_ui_agents::editor::AppChats as _;

use self::diff::LineDiff;
pub(crate) use self::overlay::render_overlay;
pub(crate) use self::request::handle_result;
use self::target::{BufferEdit, EditTarget, TargetText};
use self::view::{InlineEditEvent, InlineEditView, Note, ViewModel, ViewPhase};
use crate::agent_registry::AgentRegistry;
use crate::workspace::editor_spacers::{EditorSpacers, SpacerLayer};
use crate::workspace::{CresoWorkspace, EditorSlot};

type WorkspaceCx<'a> = Context<'a, CresoWorkspace>;

/// One open inline edit, kept in its editor's slot.
pub(crate) struct InlineEdit {
    view: Entity<InlineEditView>,
    target: EditTarget,
    phase: Phase,
    note: Option<Note>,
    /// Display name of the agent the next request uses (empty when none is available).
    agent: SharedString,
    /// The rows last given to the editor.
    rows: Option<decorations::EditorRows>,
    decorations: LineDecorationCollection,
    /// Editor line height and UI scale when the editor was not laid out yet.
    fallback_line_height: f32,
    ui_scale: f32,
    _events: Subscription,
}

/// Where an inline edit is.
enum Phase {
    /// The field waits for an instruction.
    Prompt,
    /// The agent works on the instruction.
    Working {
        session: LocalSessionId,
        snapshot: TargetText,
    },
    /// The agent's proposal is shown.
    Proposal(Rc<Proposal>),
}

/// A replacement the agent proposed for the target.
struct Proposal {
    snapshot: TargetText,
    replacement: String,
    diff: LineDiff,
    /// The added lines as the editor draws them (tabs expanded).
    added: Rc<[SharedString]>,
}

impl InlineEdit {
    fn view_model(&self) -> ViewModel {
        let phase = match &self.phase {
            Phase::Prompt => ViewPhase::Prompt,
            Phase::Working { .. } => ViewPhase::Working,
            Phase::Proposal(proposal) => ViewPhase::Proposal {
                added: proposal.diff.added.len(),
                removed: proposal.diff.removed.len(),
            },
        };
        ViewModel {
            phase,
            agent: self.agent.clone(),
            note: self.note.clone(),
        }
    }

    const fn session(&self) -> Option<LocalSessionId> {
        match self.phase {
            Phase::Working { session, .. } => Some(session),
            Phase::Prompt | Phase::Proposal(_) => None,
        }
    }

    /// Back to the prompt field with `note`, stopping a running request.
    fn back_to_prompt(&mut self, note: Option<Note>, cx: &mut App) {
        if let Some(session) = self.session() {
            AgentRegistry::discard_ephemeral_session(session, &mut cx.chats());
        }
        self.phase = Phase::Prompt;
        self.note = note;
    }

    /// Pushes the current state to the field and the editor's rows.
    fn sync(&mut self, editor: &Entity<EditorState>, spacers: &EditorSpacers, cx: &mut App) {
        let model = self.view_model();
        self.view.update(cx, |view, cx| view.set_model(model, cx));
        decorations::sync(self, editor, spacers, cx);
    }
}

/// `Edit with Agent` (`⌘⇧I`): opens the prompt field at the selection, or at the cursor's line,
/// in the focused editor. Focuses the field when one is open already.
pub(crate) fn open(ws: &mut CresoWorkspace, window: &mut Window, cx: &mut WorkspaceCx<'_>) {
    let Some(doc_id) = ws.active_focused_doc_id() else {
        return;
    };
    if ws.markdown_previews.contains_key(&doc_id) {
        return;
    }
    let agent = ws
        .chat()
        .resolve_oneshot_provider(&ws.config.inline_edit_agent, cx)
        .map_or_else(SharedString::default, |p| p.display_name().into());
    let fallback_line_height = ws.config.font_size * ws.config.ui_scale * 1.5;
    let ui_scale = ws.config.ui_scale;
    let Some(slot) = ws.editors.get_mut(&doc_id) else {
        return;
    };
    if let Some(inline) = &slot.inline_edit {
        inline
            .view
            .update(cx, |view, cx| view.focus_input(window, cx));
        return;
    }
    let editor = slot.state.clone();
    let spacers = slot.spacers.clone();
    let (target, editable) = {
        let state = editor.read(cx);
        (
            EditTarget::from_selection(state.text(), state.selected_range()),
            state.is_editable(),
        )
    };
    if !editable {
        ws.set_error(tr!("app.inline_edit.edit_with_agent_this_file_is"));
        cx.notify();
        return;
    }
    let placeholder = if target.range == target.lines && target.lines.start == target.lines.end {
        tr!("app.inline_edit.describe_the_code_to_write_here")
    } else {
        tr!("app.inline_edit.describe_the_change")
    };
    let model = ViewModel {
        phase: ViewPhase::Prompt,
        agent: agent.clone(),
        note: None,
    };
    let view = cx.new(|cx| InlineEditView::new(placeholder, model, window, cx));
    let events = cx.subscribe_in(&view, window, move |ws, _, event, window, cx| {
        on_view_event(ws, doc_id, event, window, cx);
    });
    let decorations = editor.update(cx, |state, cx| {
        state.create_line_decorations_collection(decorations::empty(), cx)
    });
    let mut inline = InlineEdit {
        view: view.clone(),
        target,
        phase: Phase::Prompt,
        note: None,
        agent,
        rows: None,
        decorations,
        fallback_line_height,
        ui_scale,
        _events: events,
    };
    inline.sync(&editor, &spacers, cx);
    slot.inline_edit = Some(inline);
    view.update(cx, |view, cx| view.focus_input(window, cx));
    cx.notify();
}

fn on_view_event(
    ws: &mut CresoWorkspace,
    doc_id: DocumentId,
    event: &InlineEditEvent,
    window: &mut Window,
    cx: &mut WorkspaceCx<'_>,
) {
    let Some(phase) = ws
        .editors
        .get(&doc_id)
        .and_then(|slot| slot.inline_edit.as_ref())
        .map(|inline| match inline.phase {
            Phase::Prompt => ViewPhase::Prompt,
            Phase::Working { .. } => ViewPhase::Working,
            Phase::Proposal(_) => ViewPhase::Proposal {
                added: 0,
                removed: 0,
            },
        })
    else {
        return;
    };
    match (event, phase) {
        (InlineEditEvent::Submit(instruction), ViewPhase::Prompt | ViewPhase::Proposal { .. }) => {
            request::send(ws, doc_id, instruction, cx);
        }
        (InlineEditEvent::Accept, ViewPhase::Proposal { .. }) => accept(ws, doc_id, window, cx),
        (InlineEditEvent::Cancel | InlineEditEvent::Escape, ViewPhase::Working) => {
            update(ws, doc_id, cx, |inline, cx| {
                inline.back_to_prompt(Some(Note::info(tr!("app.inline_edit.stopped"))), cx);
            });
        }
        (InlineEditEvent::Escape | InlineEditEvent::Reject | InlineEditEvent::Close, _) => {
            close(ws, doc_id, window, cx);
        }
        _ => {}
    }
}

/// Runs `change` on the open inline edit of `doc_id` and pushes the result to the screen.
fn update(
    ws: &mut CresoWorkspace,
    doc_id: DocumentId,
    cx: &mut WorkspaceCx<'_>,
    change: impl FnOnce(&mut InlineEdit, &mut App),
) {
    let Some(slot) = ws.editors.get_mut(&doc_id) else {
        return;
    };
    let editor = slot.state.clone();
    let spacers = slot.spacers.clone();
    let Some(inline) = slot.inline_edit.as_mut() else {
        return;
    };
    change(inline, cx);
    inline.sync(&editor, &spacers, cx);
    cx.notify();
}

/// Applies the shown proposal as one undo step, unless its lines changed in the meantime.
fn accept(
    ws: &mut CresoWorkspace,
    doc_id: DocumentId,
    window: &mut Window,
    cx: &mut WorkspaceCx<'_>,
) {
    let Some(slot) = ws.editors.get_mut(&doc_id) else {
        return;
    };
    let editor = slot.state.clone();
    let spacers = slot.spacers.clone();
    let Some(inline) = slot.inline_edit.as_mut() else {
        return;
    };
    let Phase::Proposal(proposal) = &inline.phase else {
        return;
    };
    let proposal = proposal.clone();
    let range = inline.target.range.clone();
    if !target::still_matches(editor.read(cx).text(), &inline.target, &proposal.snapshot) {
        inline.back_to_prompt(Some(stale_note()), cx);
        inline.sync(&editor, &spacers, cx);
        cx.notify();
        return;
    }
    if let Some(inline) = slot.inline_edit.take() {
        teardown(&inline, &editor, &spacers, cx);
    }
    editor.update(cx, |state, cx| {
        replace_range(state, range, &proposal.replacement, window, cx);
        state.focus(window, cx);
    });
    cx.notify();
}

fn replace_range(
    state: &mut EditorState,
    range: std::ops::Range<usize>,
    replacement: &str,
    window: &mut Window,
    cx: &mut Context<'_, EditorState>,
) {
    use creso_kit::EntityInputHandler as _;
    use creso_kit::component::input::RopeExt as _;
    let text = state.text();
    let range_utf16 =
        text.offset_to_offset_utf16(range.start)..text.offset_to_offset_utf16(range.end);
    state.replace_text_in_range(Some(range_utf16), replacement, window, cx);
    let end = range.start + replacement.len();
    state.set_selected_range(end..end, cx);
}

/// Closes the inline edit of `doc_id` and puts the focus back into its editor.
fn close(
    ws: &mut CresoWorkspace,
    doc_id: DocumentId,
    window: &mut Window,
    cx: &mut WorkspaceCx<'_>,
) {
    let Some(slot) = ws.editors.get_mut(&doc_id) else {
        return;
    };
    let editor = slot.state.clone();
    let spacers = slot.spacers.clone();
    let Some(inline) = slot.inline_edit.take() else {
        return;
    };
    teardown(&inline, &editor, &spacers, cx);
    editor.update(cx, |state, cx| state.focus(window, cx));
    cx.notify();
}

/// Stops the request and removes the field's rows and decorations from the editor.
fn teardown(
    inline: &InlineEdit,
    editor: &Entity<EditorState>,
    spacers: &EditorSpacers,
    cx: &mut App,
) {
    if let Some(session) = inline.session() {
        AgentRegistry::discard_ephemeral_session(session, &mut cx.chats());
    }
    inline.decorations.dispose(cx);
    spacers.set(SpacerLayer::InlineEdit, Vec::new(), editor, cx);
}

/// Drops an inline edit whose editor is going away (the tab was closed).
pub(crate) fn discard(slot: &mut EditorSlot, cx: &mut App) {
    if let Some(inline) = slot.inline_edit.take() {
        teardown(&inline, &slot.state, &slot.spacers, cx);
    }
}

/// `⌘⏎` (`Ctrl+Enter`) in the editor: accepts the shown proposal. Returns whether it did.
pub(crate) fn accept_from_editor(
    ws: &mut CresoWorkspace,
    doc_id: DocumentId,
    window: &mut Window,
    cx: &mut WorkspaceCx<'_>,
) -> bool {
    if !proposal_shown_in_focused_editor(ws, doc_id, window, cx) {
        return false;
    }
    accept(ws, doc_id, window, cx);
    true
}

/// `Esc` in the editor: rejects the shown proposal. Returns whether it did.
pub(crate) fn reject_from_editor(
    ws: &mut CresoWorkspace,
    doc_id: DocumentId,
    window: &mut Window,
    cx: &mut WorkspaceCx<'_>,
) -> bool {
    if !proposal_shown_in_focused_editor(ws, doc_id, window, cx) {
        return false;
    }
    close(ws, doc_id, window, cx);
    true
}

fn proposal_shown_in_focused_editor(
    ws: &CresoWorkspace,
    doc_id: DocumentId,
    window: &Window,
    cx: &App,
) -> bool {
    ws.editors.get(&doc_id).is_some_and(|slot| {
        slot.inline_edit
            .as_ref()
            .is_some_and(|inline| matches!(inline.phase, Phase::Proposal(_)))
            && slot.state.read(cx).focus_handle(cx).is_focused(window)
    })
}

/// Follows the editor's edits: moves the target with edits above it, and drops a running
/// request or a shown proposal once its lines were edited.
pub(crate) fn follow_edits(slot: &mut EditorSlot, edits: &[(InputEdit, Rope)], cx: &mut App) {
    let editor = slot.state.clone();
    let spacers = slot.spacers.clone();
    let Some(inline) = slot.inline_edit.as_mut() else {
        return;
    };
    let mut touched = false;
    for (edit, _) in edits {
        touched |= inline.target.follow(BufferEdit {
            start: edit.start_byte,
            old_end: edit.old_end_byte,
            new_end: edit.new_end_byte,
        });
    }
    let snapshot = match &inline.phase {
        Phase::Prompt => None,
        Phase::Working { snapshot, .. } => Some(snapshot),
        Phase::Proposal(proposal) => Some(&proposal.snapshot),
    };
    // An empty list (a token-aware undo) does not say what changed: compare the text.
    let stale = snapshot.is_some_and(|snapshot| {
        touched
            || (edits.is_empty()
                && !target::still_matches(editor.read(cx).text(), &inline.target, snapshot))
    });
    if stale {
        inline.back_to_prompt(Some(stale_note()), cx);
    }
    inline.sync(&editor, &spacers, cx);
}

fn stale_note() -> Note {
    Note::error(tr!("app.inline_edit.the_lines_were_edited_in_the"))
}

/// The provider of an inline edit or a conflict proposal and its model: the Inline edit model only applies to the
/// Inline edit agent picked in Settings.
pub(crate) fn provider_and_model(
    ws: &CresoWorkspace,
    cx: &App,
) -> Option<(ProviderId, Option<String>)> {
    let provider = ws
        .chat()
        .resolve_oneshot_provider(&ws.config.inline_edit_agent, cx)?;
    let model = (ProviderId::parse(&ws.config.inline_edit_agent) == Some(provider))
        .then(|| ws.config.inline_edit_model.trim().to_owned())
        .filter(|model| !model.is_empty());
    Some((provider, model))
}
