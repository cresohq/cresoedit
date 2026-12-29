//! Sending an inline edit to the agent and turning its reply into a proposal.

use std::rc::Rc;

use creso_agents::LocalSessionId;
use creso_core::{Document, DocumentId};
use creso_kit::SharedString;

use super::diff::{expand_tabs, line_diff};
use super::prompt::{EditRequest, build_prompt, extract_replacement};
use super::target::{MAX_SELECTION_BYTES, TargetText};
use super::view::Note;
use super::{Phase, Proposal, WorkspaceCx, provider_and_model, update};
use crate::agent_registry::{EphemeralFailure, EphemeralRequest, EphemeralResult};
use crate::workspace::CresoWorkspace;

/// Sends `instruction` with the target's text to the agent (`Enter` in the field).
pub(super) fn send(
    ws: &mut CresoWorkspace,
    doc_id: DocumentId,
    instruction: &str,
    cx: &mut WorkspaceCx<'_>,
) {
    let instruction = instruction.trim();
    if instruction.is_empty() {
        return;
    }
    let Some((provider, model)) = provider_and_model(ws, cx) else {
        update(ws, doc_id, cx, |inline, cx| {
            inline.back_to_prompt(
                Some(Note::error(tr!(
                    "app.request.no_agent_available_install_one_in"
                ))),
                cx,
            );
        });
        return;
    };
    let (language, file_name) = ws.tabs.document(doc_id).map_or_else(
        || (String::from("Plain Text"), None),
        |doc| {
            let name = doc.path().map(|_| Document::display_name(doc));
            (doc.language().display_name().to_owned(), name)
        },
    );
    let Some(snapshot) = ws.editors.get(&doc_id).and_then(|slot| {
        let inline = slot.inline_edit.as_ref()?;
        inline.target.read(slot.state.read(cx).text())
    }) else {
        return;
    };
    if snapshot.selection.len() > MAX_SELECTION_BYTES {
        update(ws, doc_id, cx, |inline, cx| {
            inline.back_to_prompt(
                Some(Note::error(tr!(
                    "app.request.the_selection_is_too_large_for"
                ))),
                cx,
            );
        });
        return;
    }
    let prompt = build_prompt(&EditRequest {
        instruction,
        language: &language,
        file_name: file_name.as_deref(),
        text: &snapshot,
    });
    // A request still running for an earlier instruction stops first.
    update(ws, doc_id, cx, |inline, cx| inline.back_to_prompt(None, cx));
    let spawned = ws.with_chat(cx, |chat, cx| {
        chat.spawn_ephemeral_agent_session(
            EphemeralRequest {
                provider,
                model,
                title: tr!("app.request.inline_edit").to_owned(),
                prompt,
            },
            cx,
        )
    });
    let agent: SharedString = provider.display_name().into();
    update(ws, doc_id, cx, move |inline, _| {
        inline.agent = agent;
        match spawned {
            Ok(session) => {
                inline.phase = Phase::Working { session, snapshot };
                inline.note = None;
            }
            Err(err) => inline.note = Some(Note::error(err.text())),
        }
    });
}

/// Takes the result of the hidden session `local_id` if an inline edit of this window waits
/// for it; returns the result otherwise, for the next consumer (AI commit messages).
pub(crate) fn handle_result(
    ws: &mut CresoWorkspace,
    local_id: LocalSessionId,
    result: EphemeralResult,
    cx: &mut WorkspaceCx<'_>,
) -> Option<EphemeralResult> {
    let found = ws.editors.iter().find_map(|(doc_id, slot)| {
        let inline = slot.inline_edit.as_ref()?;
        match &inline.phase {
            Phase::Working { session, snapshot } if *session == local_id => {
                Some((*doc_id, snapshot.clone()))
            }
            _ => None,
        }
    });
    let Some((doc_id, snapshot)) = found else {
        return Some(result);
    };
    let tab_size = ws.config.tab_size;
    let outcome = proposal_from(result, snapshot, tab_size);
    update(ws, doc_id, cx, move |inline, _| match outcome {
        Ok(proposal) if proposal.diff.is_empty() => {
            inline.phase = Phase::Prompt;
            inline.note = Some(Note::info(tr!("app.request.the_agent_proposed_no_change")));
        }
        Ok(proposal) => {
            inline.phase = Phase::Proposal(Rc::new(proposal));
            inline.note = None;
        }
        Err(note) => {
            inline.phase = Phase::Prompt;
            inline.note = Some(note);
        }
    });
    None
}

fn proposal_from(
    result: EphemeralResult,
    snapshot: TargetText,
    tab_size: usize,
) -> Result<Proposal, Note> {
    let reply = match result {
        Ok(Some(reply)) => reply,
        Ok(None) => return Err(Note::error(tr!("app.request.the_agent_returned_no_answer"))),
        Err(EphemeralFailure::Error(err)) => return Err(Note::error(err.text())),
        Err(EphemeralFailure::Exited) => {
            return Err(Note::error(tr!(
                "app.request.the_agent_exited_before_finishing"
            )));
        }
    };
    let replacement = extract_replacement(&reply, &snapshot.selection)
        .map_err(|_| Note::error(tr!("app.request.the_agent_returned_no_answer")))?;
    let new_lines = replaced_lines(&snapshot, &replacement);
    let diff = line_diff(&snapshot.lines, &new_lines);
    // The reply comes back with `\n` breaks: keep a CRLF file CRLF.
    let crlf = [&snapshot.before, &snapshot.selection, &snapshot.after]
        .iter()
        .any(|text| text.contains("\r\n"));
    let replacement = if crlf {
        replacement.replace('\n', "\r\n")
    } else {
        replacement
    };
    let added = diff
        .added
        .iter()
        .map(|line| SharedString::from(expand_tabs(line, tab_size)))
        .collect();
    Ok(Proposal {
        snapshot,
        replacement,
        diff,
        added,
    })
}

/// The target's lines with the selection replaced by `replacement`.
fn replaced_lines(snapshot: &TargetText, replacement: &str) -> String {
    // The lines start with the end of `before` and end with the start of `after`.
    let prefix_len = snapshot
        .before
        .rfind('\n')
        .map_or(snapshot.before.len(), |i| snapshot.before.len() - i - 1);
    let prefix = snapshot
        .before
        .get(snapshot.before.len() - prefix_len..)
        .unwrap_or_default();
    let rest_of_line = snapshot.after.split('\n').next().unwrap_or_default();
    let suffix = rest_of_line.strip_suffix('\r').unwrap_or(rest_of_line);
    format!("{prefix}{replacement}{suffix}")
}

#[cfg(test)]
mod tests {
    use super::{proposal_from, replaced_lines};
    use crate::agent_registry::EphemeralFailure;
    use crate::inline_edit::target::TargetText;
    use creso_chats::words::ChatError;

    fn snapshot() -> TargetText {
        TargetText {
            before: String::from("fn a() {\n    let x = "),
            selection: String::from("load()"),
            after: String::from(";\n}"),
            lines: String::from("    let x = load();"),
        }
    }

    #[test]
    fn the_selection_is_replaced_inside_its_lines() {
        assert_eq!(
            replaced_lines(&snapshot(), "load()?"),
            "    let x = load()?;"
        );
    }

    #[test]
    fn a_reply_becomes_a_diff_of_the_whole_lines() {
        let proposal = proposal_from(Ok(Some(String::from("```\nload()?\n```"))), snapshot(), 4);
        let proposal = proposal.ok();
        assert_eq!(
            proposal.as_ref().map(|p| p.replacement.as_str()),
            Some("load()?")
        );
        assert_eq!(
            proposal.map(|p| p.added.to_vec()),
            Some(vec!["    let x = load()?;".into()])
        );
    }

    #[test]
    fn a_crlf_file_gets_crlf_line_breaks() {
        let mut crlf = snapshot();
        crlf.after = String::from(";\r\n}");
        let proposal = proposal_from(Ok(Some(String::from("a\nb"))), crlf, 4).ok();
        assert_eq!(
            proposal.map(|p| p.replacement),
            Some(String::from("a\r\nb"))
        );
    }

    #[test]
    fn failures_become_notes_at_the_field() {
        let error = proposal_from(
            Err(EphemeralFailure::Error(ChatError::Message(String::from(
                "Not signed in",
            )))),
            snapshot(),
            4,
        );
        assert_eq!(
            error.err().map(|note| note.text),
            Some("Not signed in".into())
        );
        let empty = proposal_from(Ok(Some(String::from("  "))), snapshot(), 4);
        assert!(empty.is_err());
        assert!(proposal_from(Err(EphemeralFailure::Exited), snapshot(), 4).is_err());
    }
}
