//! The proposals this editor shows, for the chat logic that asks about them.
//!
//! Which answer came first is decided here, on the one thread that hears both the dialog and the
//! phones: whoever takes the sender out of [`Decision`] decided.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Arc;

use async_channel::{Receiver, Sender};
use creso_agents::creso_mcp::setup::ChangeOutcome;
use creso_chats_client::protocol::{SetupAnswer, SetupQuestion};
use creso_chats_client::words::ChatError;
use creso_kit::component::WindowExt as _;
use creso_kit::{App, BorrowAppContext as _, Global, Task};
use creso_remote::SetupProposalDto;

use super::bridge::Target;
use super::proposal::{Proposal, ProposalRow};
use crate::creso_mcp::setup::results_text;

/// How a proposal ended.
pub(super) enum End {
    /// Apply the checked changes of this proposal.
    Apply(Proposal, By),
    Reject(By),
    /// The chat was stopped or closed.
    TakenBack,
    /// The window is gone.
    WindowClosed,
}

/// Who answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum By {
    Dialog,
    Phone,
}

/// Takes the first end of a proposal and ignores the others.
#[derive(Default)]
pub(super) struct Decision(Cell<Option<Sender<End>>>);

impl Decision {
    pub(super) fn new() -> (Rc<Self>, Receiver<End>) {
        let (sender, end) = async_channel::bounded(1);
        (Rc::new(Self(Cell::new(Some(sender)))), end)
    }

    /// Whether this was the first end.
    pub(super) fn end(&self, end: End) -> bool {
        // Nobody takes the end of a proposal whose task is gone.
        self.0
            .take()
            .is_some_and(|sender| sender.try_send(end).is_ok())
    }
}

/// What became of each change, or why nothing could be done.
pub(super) type Outcomes = Result<Vec<ChangeOutcome>, String>;

/// A proposal that is shown or being applied.
pub(super) struct Open {
    /// As it was proposed. What is checked in the dialog is not known here.
    pub(super) proposal: Proposal,
    pub(super) target: Target,
    /// Its dialog.
    pub(super) dialog: Option<usize>,
    pub(super) decision: Rc<Decision>,
    /// Says that the user decided, or how the proposal ended without that.
    pub(super) decided: Receiver<SetupAnswer>,
    pub(super) result: Receiver<Outcomes>,
}

/// The open proposals by their names.
#[derive(Default)]
struct OpenProposals {
    open: BTreeMap<String, Open>,
    /// How many chat managers are gone.
    ended: usize,
}

impl Global for OpenProposals {}

pub(super) fn add(id: String, open: Open, cx: &mut App) {
    cx.default_global::<OpenProposals>().open.insert(id, open);
}

fn get<'a>(id: &str, cx: &'a App) -> Option<&'a Open> {
    cx.try_global::<OpenProposals>()?.open.get(id)
}

fn remove(id: &str, cx: &mut App) -> Option<Open> {
    get(id, cx)?;
    cx.update_global::<OpenProposals, _>(|all, _| all.open.remove(id))
}

/// What a phone sees of `proposal`.
pub(super) fn for_phones(id: &str, proposal: &Proposal) -> Arc<SetupProposalDto> {
    Arc::new(SetupProposalDto {
        request_id: id.to_owned(),
        reason: proposal.reason.clone(),
        changes: proposal.rows.iter().map(ProposalRow::for_phones).collect(),
    })
}

/// Answers a question about the proposal `id` that is shown already.
pub(crate) fn ask(id: String, question: SetupQuestion, cx: &mut App) -> Task<SetupAnswer> {
    let answer = match question {
        // The one who shows proposals takes care of these.
        SetupQuestion::Show { .. } => SetupAnswer::NoWindow,
        SetupQuestion::Decision => return decision(id, cx),
        SetupQuestion::Result => return result(&id, cx),
        SetupQuestion::Answer(checked) => SetupAnswer::Taken(from_phone(&id, checked, cx)),
        SetupQuestion::Close => {
            // One the user answered just before stays, until its result is asked for.
            if get(&id, cx).is_some_and(|open| open.decision.end(End::TakenBack))
                && let Some(open) = remove(&id, cx)
            {
                close_dialog(&open.target, open.dialog, cx);
            }
            SetupAnswer::Closed
        }
    };
    Task::ready(answer)
}

fn decision(id: String, cx: &App) -> Task<SetupAnswer> {
    let Some(decided) = get(&id, cx).map(|open| open.decided.clone()) else {
        return Task::ready(SetupAnswer::Gone);
    };
    cx.spawn(async move |cx| {
        let decided = decided.recv().await.unwrap_or(SetupAnswer::Gone);
        if decided != SetupAnswer::Decided {
            // Nobody asks for a result.
            cx.update(|cx| remove(&id, cx));
        }
        decided
    })
}

fn result(id: &str, cx: &mut App) -> Task<SetupAnswer> {
    const LOST: &str = "CresoEdit lost this proposal.";
    let Some(open) = remove(id, cx) else {
        return Task::ready(SetupAnswer::Result(Err(LOST.to_owned())));
    };
    cx.spawn(async move |_| {
        let outcomes = open
            .result
            .recv()
            .await
            .unwrap_or_else(|_| Err(LOST.to_owned()));
        SetupAnswer::Result(outcomes.and_then(|outcomes| results_text(&outcomes)))
    })
}

/// A phone answers the proposal `id`: apply the changes at `checked`, or reject all.
fn from_phone(id: &str, checked: Option<Vec<usize>>, cx: &mut App) -> Result<(), ChatError> {
    let open = get(id, cx).ok_or(ChatError::AlreadyAnswered)?;
    let end = match checked {
        Some(checked) => {
            let chosen = open.proposal.chosen_on_phone(&checked);
            End::Apply(chosen.ok_or(ChatError::SetupOnComputer)?, By::Phone)
        }
        None => End::Reject(By::Phone),
    };
    if !open.decision.end(end) {
        return Err(ChatError::AlreadyAnswered);
    }
    let (target, dialog) = (open.target.clone(), open.dialog);
    close_dialog(&target, dialog, cx);
    Ok(())
}

fn close_dialog(target: &Target, dialog: Option<usize>, cx: &mut App) {
    let Some(dialog) = dialog else {
        return;
    };
    let closed = target
        .handle
        .update(cx, |_, window, cx| window.close_dialog_by_id(dialog, cx));
    if closed.is_err() {
        tracing::debug!("The window of a proposal closed together with it");
    }
}

/// The chat manager is gone, and with it the agents: nobody waits for an answer any more.
pub(crate) fn close_all(cx: &mut App) {
    let proposals = cx.default_global::<OpenProposals>();
    proposals.ended += 1;
    for open in std::mem::take(&mut proposals.open).values() {
        if open.decision.end(End::TakenBack) {
            close_dialog(&open.target, open.dialog, cx);
        }
    }
}

/// Changes with every [`close_all`], so a proposal that is still being checked is not shown for a
/// chat manager that is gone.
pub(crate) fn ended_managers(cx: &App) -> usize {
    cx.try_global::<OpenProposals>().map_or(0, |all| all.ended)
}
