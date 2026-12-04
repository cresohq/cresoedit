//! Pure helpers for local history views (no GPUI).

use std::fmt::Write as _;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use creso_agents::{ChatMessage, ChatMessageRole, ToolCallStatus};
use creso_history::{RevertConflict, RevertOutcome, RevertPlan, TimelineEntry, VersionSource};
use jiff::tz::TimeZone;

/// Whether the turn started by the user prompt `prompt_id` ran file-edit tool calls.
pub(crate) fn turn_edited_files(messages: &[Arc<ChatMessage>], prompt_id: u64) -> bool {
    messages
        .iter()
        .skip_while(|message| message.id != prompt_id)
        .skip(1)
        .take_while(|message| message.role != ChatMessageRole::User)
        .flat_map(|message| &message.tool_calls)
        .any(|call| call.status != ToolCallStatus::Failed && call.is_file_edit())
}

/// Confirmation text for undoing one agent turn.
pub(crate) fn describe_undo_plan(plan: &RevertPlan) -> String {
    let mut detail = String::from("Restores these files to how they were before this message:\n");
    for path in plan.file_paths() {
        let _ = writeln!(detail, "• {}", path.display());
    }
    detail.push_str("\nChanges made by other agents or by you afterwards are kept.");
    if plan.shared_changes() > 0 {
        let _ = write!(
            detail,
            "\n\n{} change(s) happened while another agent edited the same file and are kept.",
            plan.shared_changes()
        );
    }
    if !plan.conflicts().is_empty() {
        detail.push_str("\n\nLeft as they are:\n");
        detail.push_str(&describe_conflicts(plan.conflicts()));
    }
    detail
}

/// One line per skipped file with its reason.
pub(crate) fn describe_conflicts(conflicts: &[RevertConflict]) -> String {
    let mut list = String::new();
    for conflict in conflicts {
        let _ = writeln!(list, "{} — {}", conflict.path.display(), conflict.reason);
    }
    list
}

/// Status line and chat note after undoing a turn.
pub(crate) fn undo_summary(outcome: &RevertOutcome) -> String {
    let restored = outcome.restored.len();
    let mut summary = if restored == 1 {
        String::from("Undid this message's changes in 1 file.")
    } else {
        format!("Undid this message's changes in {restored} files.")
    };
    if !outcome.late_conflicts.is_empty() {
        let _ = write!(
            summary,
            " {} file(s) changed in the meantime and were left as they are.",
            outcome.late_conflicts.len()
        );
    }
    summary
}

/// Who or what produced a version, for the history list.
pub(crate) fn entry_title(entry: &TimelineEntry) -> String {
    match (&entry.owner_label, entry.source) {
        (Some(label), VersionSource::Disk) => label.clone(),
        (None, VersionSource::Disk) => String::from("Saved or changed on disk"),
        (_, VersionSource::Baseline) => String::from("Before the first recorded change"),
        (_, VersionSource::Revert) => String::from("Agent changes undone"),
        (_, VersionSource::Restore) => String::from("Earlier version restored"),
    }
}

/// `+3 −1`, `deleted`, or an empty string.
pub(crate) fn entry_stats(entry: &TimelineEntry) -> String {
    if !entry.exists {
        return String::from("deleted");
    }
    match (entry.lines_added, entry.lines_removed) {
        (0, 0) => String::new(),
        (added, removed) => format!("+{added} −{removed}"),
    }
}

/// `14:32:10` for today, `Mon 03 Dec 14:32` otherwise (in `tz`).
pub(crate) fn entry_time(at: SystemTime, now: SystemTime, tz: &TimeZone) -> String {
    let zoned = |time: SystemTime| {
        let duration = time.duration_since(UNIX_EPOCH).ok()?;
        let secs = i64::try_from(duration.as_secs()).ok()?;
        let ts = jiff::Timestamp::new(secs, 0).ok()?;
        Some(ts.to_zoned_datetime(tz.clone()))
    };
    let (Some(at), Some(now)) = (zoned(at), zoned(now)) else {
        return String::new();
    };
    if at.date() == now.date() {
        at.strftime("%H:%M:%S").to_string()
    } else {
        at.strftime("%a %d %b %H:%M").to_string()
    }
}

#[cfg(test)]
mod tests;
