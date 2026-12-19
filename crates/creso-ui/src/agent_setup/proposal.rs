//! State of one proposal: checking every change before the dialog opens, which rows the user
//! checked, and the result per change for the agent.

use std::collections::BTreeMap;

use creso_agents::creso_mcp::setup::{ChangeOutcome, ChangeRequest, ChangeStatus};
use creso_pilot::routine::new_routine_id;

use super::context::SetupContext;
use super::plan::{Edit, PlannedChange};
use super::validate::validate;

/// Every change of a call checked, or the results that refuse the call when one is invalid:
/// the dialog opens only for a proposal without errors.
pub(crate) fn plan(
    requests: &[Result<ChangeRequest, String>],
    ctx: &SetupContext,
) -> Result<Vec<PlannedChange>, Vec<ChangeOutcome>> {
    let checked: Vec<Result<PlannedChange, String>> = requests
        .iter()
        .map(|request| {
            request
                .as_ref()
                .map_err(Clone::clone)
                .and_then(|r| validate(r, ctx))
        })
        .collect();
    if checked.iter().all(Result::is_ok) {
        let mut changes: Vec<PlannedChange> = checked.into_iter().filter_map(Result::ok).collect();
        give_new_routines_own_ids(&mut changes, ctx);
        return Ok(changes);
    }
    Err(checked
        .into_iter()
        .map(|result| match result {
            Ok(_) => ChangeOutcome::new(
                ChangeStatus::Rejected,
                "Not shown to the user because other changes are invalid. Fix them and propose again.",
            ),
            Err(error) => ChangeOutcome::new(ChangeStatus::Invalid, error),
        })
        .collect())
}

/// Every new routine is checked on its own and gets the same id: number them apart.
fn give_new_routines_own_ids(changes: &mut [PlannedChange], ctx: &SetupContext) {
    let existing: Vec<String> = ctx
        .routines()
        .map_or_default(|routines| routines.iter().map(|routine| routine.id.clone()).collect());
    let mut used: Vec<String> = Vec::new();
    for change in changes {
        let Edit::Routine(routine) = &mut change.edit else {
            continue;
        };
        let is_new = !existing.contains(&routine.id);
        if is_new && used.contains(&routine.id) {
            routine.id =
                new_routine_id(ctx.now_ms, existing.iter().chain(&used).map(String::as_str));
        }
        used.push(routine.id.clone());
    }
}

/// One row of the dialog.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ProposalRow {
    pub(crate) change: PlannedChange,
    pub(crate) checked: bool,
}

/// The open dialog's state.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Proposal {
    /// Which chat asks (`Claude Code · Set up Python`).
    pub(crate) chat: String,
    /// The agent's one-line reason.
    pub(crate) reason: Option<String>,
    pub(crate) rows: Vec<ProposalRow>,
}

impl Proposal {
    /// A proposal with every change checked.
    pub(crate) fn new(chat: String, reason: Option<String>, changes: Vec<PlannedChange>) -> Self {
        Self {
            chat,
            reason,
            rows: changes
                .into_iter()
                .map(|change| ProposalRow {
                    change,
                    checked: true,
                })
                .collect(),
        }
    }

    /// Checks or unchecks row `index`.
    pub(crate) fn toggle(&mut self, index: usize) {
        if let Some(row) = self.rows.get_mut(index) {
            row.checked = !row.checked;
        }
    }

    /// How many rows are checked.
    pub(crate) fn selected_count(&self) -> usize {
        self.rows.iter().filter(|row| row.checked).count()
    }

    /// The checked edits with their row index, in order.
    pub(crate) fn selected(&self) -> Vec<(usize, Edit)> {
        self.rows
            .iter()
            .enumerate()
            .filter(|(_, row)| row.checked)
            .map(|(index, row)| (index, row.change.edit.clone()))
            .collect()
    }

    /// Which rows are checked.
    pub(crate) fn checked(&self) -> Vec<bool> {
        self.rows.iter().map(|row| row.checked).collect()
    }
}

/// The result per change: unchecked rows were rejected, checked ones applied or failed.
pub(crate) fn outcomes(
    checked: &[bool],
    results: &BTreeMap<usize, Result<(), String>>,
) -> Vec<ChangeOutcome> {
    checked
        .iter()
        .enumerate()
        .map(|(index, checked)| {
            if !checked {
                return ChangeOutcome::new(ChangeStatus::Rejected, "The user unchecked it.");
            }
            match results.get(&index) {
                Some(Ok(())) => ChangeOutcome::plain(ChangeStatus::Applied),
                Some(Err(error)) => ChangeOutcome::new(ChangeStatus::Failed, error.clone()),
                None => ChangeOutcome::new(ChangeStatus::Failed, "It was not carried out."),
            }
        })
        .collect()
}

/// The result when the user rejected the whole proposal (or closed the dialog).
pub(crate) fn all_rejected(count: usize) -> Vec<ChangeOutcome> {
    (0..count)
        .map(|_| ChangeOutcome::new(ChangeStatus::Rejected, "The user rejected the proposal."))
        .collect()
}
