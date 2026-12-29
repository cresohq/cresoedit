//! Letting an agent propose the resolution of single conflicts. The agent is a hidden oneshot
//! session as for Edit with Agent: it sees one conflict with the code around it, refuses every
//! tool, and its answer is only shown until it is accepted.

use std::rc::Rc;

use creso_chats_client::ephemeral::{EphemeralFailure, EphemeralRequest, EphemeralResult};
use creso_chats_client::words::ChatError;
use creso_core::merge_conflict::ConflictBlock;
use creso_core::{Document, DocumentId, Rope};
use creso_kit::SharedString;
use creso_ui_agents::chats;

use super::blocks::{BlockKey, Phase, Proposal};
use super::prompt::{ConflictRequest, ReplyError, build_prompt, parse_reply};
use super::{WorkspaceCx, refresh_view};
use crate::inline_edit::diff::expand_tabs;
use crate::inline_edit::provider_and_model;
use crate::inline_edit::target::{EditTarget, MAX_SELECTION_BYTES, TargetText};
use crate::inline_edit::view::Note;
use crate::workspace::CresoWorkspace;

/// Asks the agent about one conflict (**Resolve with Agent**).
pub(super) fn resolve(
    ws: &mut CresoWorkspace,
    doc_id: DocumentId,
    key: BlockKey,
    cx: &mut WorkspaceCx<'_>,
) {
    if !super::require_editable(ws, doc_id, cx) {
        return;
    }
    let queued = ws
        .editors
        .get_mut(&doc_id)
        .and_then(|slot| slot.conflicts.as_mut())
        .and_then(|conflicts| conflicts.blocks.get_mut(key))
        .filter(|block| block.phase == Phase::Open)
        .map(|block| {
            block.phase = Phase::Queued;
            block.note = None;
        });
    if queued.is_some() {
        request_queued(ws, doc_id, cx);
    }
}

/// Asks the agent about every conflict nobody works on.
pub(super) fn resolve_all(ws: &mut CresoWorkspace, doc_id: DocumentId, cx: &mut WorkspaceCx<'_>) {
    if !super::require_editable(ws, doc_id, cx) {
        return;
    }
    let queued = ws
        .editors
        .get_mut(&doc_id)
        .and_then(|slot| slot.conflicts.as_mut())
        .is_some_and(|conflicts| conflicts.blocks.queue_open());
    if queued {
        request_queued(ws, doc_id, cx);
    }
}

fn request_queued(ws: &mut CresoWorkspace, doc_id: DocumentId, cx: &mut WorkspaceCx<'_>) {
    // Browsing on to another file must not close the tab the agent works for.
    if ws.pin_edited_preview(doc_id, cx) {
        cx.notify();
    }
    let agent = provider_and_model(ws, cx).map_or_else(SharedString::default, |(provider, _)| {
        provider.display_name().into()
    });
    if let Some(conflicts) = ws
        .editors
        .get_mut(&doc_id)
        .and_then(|slot| slot.conflicts.as_mut())
    {
        conflicts.agent = agent;
    }
    start_waiting(ws, doc_id, cx);
    if let Some(slot) = ws.editors.get_mut(&doc_id) {
        refresh_view(slot, cx);
    }
}

/// Starts the requests that wait, as far as they may run now.
pub(super) fn start_waiting(ws: &mut CresoWorkspace, doc_id: DocumentId, cx: &mut WorkspaceCx<'_>) {
    let mut started = false;
    while let Some(key) = ws
        .editors
        .get(&doc_id)
        .and_then(|slot| slot.conflicts.as_ref())
        .and_then(|conflicts| conflicts.blocks.next_to_start())
    {
        let request = start(ws, doc_id, key, cx);
        let Some(block) = ws
            .editors
            .get_mut(&doc_id)
            .and_then(|slot| slot.conflicts.as_mut())
            .and_then(|conflicts| conflicts.blocks.get_mut(key))
        else {
            break;
        };
        match request {
            Ok((request, snapshot)) => block.phase = Phase::Working { request, snapshot },
            Err(note) => {
                block.reopen(Some(Note::error(note)));
            }
        }
        started = true;
    }
    if started && let Some(slot) = ws.editors.get_mut(&doc_id) {
        refresh_view(slot, cx);
    }
}

/// Sends the request for a block. Returns its number and the block text it is for.
fn start(
    ws: &CresoWorkspace,
    doc_id: DocumentId,
    key: BlockKey,
    cx: &mut WorkspaceCx<'_>,
) -> Result<(u64, Rc<str>), SharedString> {
    let (provider, model) = provider_and_model(ws, cx)
        .ok_or_else(|| tr!("git.agent.no_agent_available_install_one_in"))?;
    let text = ws
        .editors
        .get(&doc_id)
        .and_then(|slot| {
            let block = slot.conflicts.as_ref()?.blocks.get(key)?;
            read_block(slot.state.read(cx).text(), &block.conflict)
        })
        .ok_or_else(|| tr!("git.agent.the_conflict_could_not_be_read"))?;
    if text.selection.len() > MAX_SELECTION_BYTES {
        return Err(tr!("git.agent.this_conflict_is_too_large_for").into());
    }
    let doc = ws.tabs.document(doc_id);
    let file_name = doc.map(Document::display_name);
    let prompt = build_prompt(&ConflictRequest {
        language: doc.map_or("Plain Text", |doc| doc.language().display_name()),
        file_name: file_name.as_deref(),
        before: &text.before,
        after: &text.after,
        conflict: &text.selection,
    })
    .ok_or_else(|| tr!("git.agent.the_markers_of_this_conflict_are"))?;
    let project = ws.chat().bound_agent_cwd(cx);
    let window = ws.window_id;
    let workspace = cx.weak_entity();
    let request = EphemeralRequest {
        provider,
        model,
        title: tr!("git.agent.merge_conflict").to_owned(),
        prompt,
    };
    let request = chats::ask_once(project, window, request, cx, move |request, result, cx| {
        let _ = workspace.update(cx, |ws, cx| answered(ws, doc_id, request, result, cx));
    });
    Ok((request, text.selection.into()))
}

/// The text of `block` and the code around it.
fn read_block(text: &Rope, block: &ConflictBlock) -> Option<TargetText> {
    let mut lines = EditTarget::from_selection(text, block.range.clone());
    lines.range = block.range.clone();
    lines.read(text)
}

/// The agent answered the request with this number, or could not start.
fn answered(
    ws: &mut CresoWorkspace,
    doc_id: DocumentId,
    request: u64,
    result: Result<EphemeralResult, ChatError>,
    cx: &mut WorkspaceCx<'_>,
) {
    let tab_size = ws.config.tab_size;
    let blocks = ws
        .editors
        .get_mut(&doc_id)
        .and_then(|slot| slot.conflicts.as_mut())
        .map(|conflicts| &mut conflicts.blocks);
    let block = blocks.and_then(|blocks| {
        let key = blocks.working_on(request)?.key;
        blocks.get_mut(key)
    });
    let Some(block) = block else {
        return;
    };
    let result = result.unwrap_or_else(|error| Err(EphemeralFailure::Error(error)));
    if let Phase::Working { snapshot, .. } = &block.phase {
        match proposal_from(result, snapshot.clone(), tab_size) {
            Ok(proposal) => {
                block.phase = Phase::Proposal(Rc::new(proposal));
                block.note = None;
            }
            Err(note) => {
                block.reopen(Some(Note::error(note)));
            }
        }
    }
    if let Some(slot) = ws.editors.get_mut(&doc_id) {
        refresh_view(slot, cx);
    }
    start_waiting(ws, doc_id, cx);
}

fn proposal_from(
    result: EphemeralResult,
    snapshot: Rc<str>,
    tab_size: usize,
) -> Result<Proposal, SharedString> {
    let reply = match result {
        Ok(reply) => reply.unwrap_or_default(),
        Err(EphemeralFailure::Error(error)) => return Err(error.text().into()),
        Err(EphemeralFailure::Exited) => {
            return Err(tr!("git.agent.the_agent_exited_before_finishing").into());
        }
    };
    let replacement = parse_reply(&reply, &snapshot).map_err(ReplyError::message)?;
    let added = replacement
        .lines()
        .map(|line| SharedString::from(expand_tabs(line, tab_size)))
        .collect();
    Ok(Proposal {
        snapshot,
        replacement,
        added,
    })
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use creso_core::Rope;
    use creso_core::merge_conflict::scan_conflicts;

    use super::{proposal_from, read_block};
    use creso_chats_client::ephemeral::EphemeralFailure;
    use creso_chats_client::words::ChatError;

    const BLOCK: &str = "<<<<<<< a\n1\n=======\n2\n>>>>>>> b\n";

    #[test]
    fn an_answer_becomes_a_proposal_for_the_block_it_was_asked_for() {
        let reply = String::from("<resolution>\n\tboth\n</resolution>");
        let proposal = proposal_from(Ok(Some(reply)), BLOCK.into(), 4).ok();
        assert_eq!(
            proposal.map(|p| (p.snapshot, p.replacement, p.added.to_vec())),
            Some((
                Rc::from(BLOCK),
                String::from("\tboth\n"),
                vec!["    both".into()]
            ))
        );
    }

    #[test]
    fn failures_are_told_at_the_block() {
        let message = |result| proposal_from(result, BLOCK.into(), 4).err();
        assert_eq!(
            message(Err(EphemeralFailure::Error(ChatError::Message(
                "Usage limit reached".into()
            )))),
            Some("Usage limit reached".into())
        );
        assert!(message(Err(EphemeralFailure::Exited)).is_some());
        assert!(message(Ok(None)).is_some());
        assert!(message(Ok(Some(BLOCK.into()))).is_some());
    }

    #[test]
    fn the_agent_sees_the_whole_block_and_the_lines_around_it() {
        for (before, after) in [("a\nb\n", "c\nd"), ("", ""), ("a\n", "")] {
            let text = format!("{before}{BLOCK}{after}");
            let block = scan_conflicts(&text).blocks.into_iter().next();
            let read = block.and_then(|block| read_block(&Rope::from_str(&text), &block));
            assert_eq!(
                read.map(|read| (read.before, read.selection, read.after)),
                Some((before.into(), BLOCK.into(), after.into())),
                "{text}"
            );
        }
    }
}
