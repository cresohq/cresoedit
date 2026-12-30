//! State of one proposal: checking every change before the dialog opens, which rows the user
//! checked, and the result per change for the agent.

use std::collections::BTreeMap;

use creso_agents::creso_mcp::setup::{ChangeOutcome, ChangeRequest, ChangeStatus};
use creso_pilot::routine::new_routine_id;
use creso_remote::SetupChangeDto;

use super::context::SetupContext;
use super::plan::{ConfigEdit, Edit, PlannedChange};
use super::validate::mcp_server::applied_note;
use super::validate::validate;

/// MCP server changes this chat may not propose, set aside so they do not hold back the rest:
/// the requests left, and the refusal by index into `requests`.
pub(crate) fn set_aside_refused(
    requests: &[Result<ChangeRequest, String>],
    ctx: &SetupContext,
) -> (Vec<Result<ChangeRequest, String>>, BTreeMap<usize, String>) {
    let Some(refusal) = &ctx.mcp_refusal else {
        return (requests.to_vec(), BTreeMap::new());
    };
    let mut kept = Vec::new();
    let mut refused = BTreeMap::new();
    for (index, request) in requests.iter().enumerate() {
        if matches!(request, Ok(ChangeRequest::McpServer { .. })) {
            refused.insert(index, refusal.clone());
        } else {
            kept.push(request.clone());
        }
    }
    (kept, refused)
}

/// The results of the requests left by [`set_aside_refused`] with the refused ones put back in
/// their place.
pub(crate) fn with_refused(
    refused: &BTreeMap<usize, String>,
    outcomes: Vec<ChangeOutcome>,
) -> Vec<ChangeOutcome> {
    if refused.is_empty() {
        return outcomes;
    }
    let total = outcomes.len() + refused.len();
    let mut rest = outcomes.into_iter();
    (0..total)
        .filter_map(|index| {
            refused.get(&index).map_or_else(
                || rest.next(),
                |refusal| Some(ChangeOutcome::new(ChangeStatus::Invalid, refusal.clone())),
            )
        })
        .collect()
}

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

impl ProposalRow {
    /// A new MCP server runs a program on this computer: only the user in front of it confirms
    /// that.
    const fn is_only_confirmed_here(&self) -> bool {
        matches!(self.change.edit, Edit::Config(ConfigEdit::McpServer(_)))
    }

    pub(crate) fn for_phones(&self) -> SetupChangeDto {
        SetupChangeDto {
            area: self.change.area.to_owned(),
            title: self.change.title.clone(),
            old: self.change.old.clone(),
            new: self.change.new.clone(),
            note: self.change.note.clone(),
            checked: self.checked,
            on_computer: self.is_only_confirmed_here(),
        }
    }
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
    /// A proposal with every change checked, except new MCP servers: the user checks those
    /// on purpose.
    pub(crate) fn new(chat: String, reason: Option<String>, changes: Vec<PlannedChange>) -> Self {
        Self {
            chat,
            reason,
            rows: changes
                .into_iter()
                .map(|change| {
                    let mut row = ProposalRow {
                        change,
                        checked: false,
                    };
                    row.checked = !row.is_only_confirmed_here();
                    row
                })
                .collect(),
        }
    }

    /// What the agent hears per row when it was applied (new MCP servers: the secrets left).
    pub(crate) fn applied_notes(&self) -> Vec<Option<String>> {
        self.rows
            .iter()
            .map(|row| match &row.change.edit {
                Edit::Config(ConfigEdit::McpServer(server)) => Some(applied_note(server)),
                _ => None,
            })
            .collect()
    }

    /// This proposal with exactly the rows `checked` that a phone chose. `None` when there is no
    /// such row, or one can only be confirmed on this computer.
    pub(crate) fn chosen_on_phone(&self, checked: &[usize]) -> Option<Self> {
        let mut chosen = self.clone();
        for row in &mut chosen.rows {
            row.checked = false;
        }
        for index in checked {
            let row = chosen.rows.get_mut(*index);
            row.filter(|row| !row.is_only_confirmed_here())?.checked = true;
        }
        (!checked.is_empty()).then_some(chosen)
    }

    /// Tells the agent which changes the user could not confirm on the phone.
    pub(crate) fn explain_left_out(&self, outcomes: &mut [ChangeOutcome]) {
        for (row, outcome) in self.rows.iter().zip(outcomes) {
            if row.is_only_confirmed_here() {
                *outcome = ChangeOutcome::new(
                    ChangeStatus::Rejected,
                    "The user answered on the phone, where a new MCP server cannot be confirmed. \
                    Propose it again if the user wants to confirm it on the computer.",
                );
            }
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

/// The result per change: unchecked rows were rejected, checked ones applied (with the row's
/// note from `notes`) or failed.
pub(crate) fn outcomes(
    checked: &[bool],
    notes: &[Option<String>],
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
                Some(Ok(())) => notes.get(index).cloned().flatten().map_or_else(
                    || ChangeOutcome::plain(ChangeStatus::Applied),
                    |note| ChangeOutcome::new(ChangeStatus::Applied, note),
                ),
                Some(Err(error)) => ChangeOutcome::new(ChangeStatus::Failed, error.clone()),
                None => ChangeOutcome::new(ChangeStatus::Failed, "It was not carried out."),
            }
        })
        .collect()
}
