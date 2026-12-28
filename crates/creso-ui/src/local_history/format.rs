//! Pure helpers for local history views (no GPUI).

use std::fmt::{Display, Write as _};
use std::path::Path;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use creso_agents::{ChatMessage, ChatMessageRole, ToolCallStatus};
use creso_history::{RevertOutcome, RevertPlan, TimelineEntry, VersionSource};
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
    let mut detail = String::from(tr!(
        "local_history.local_history.restores_these_files_to_how_they"
    ));
    for path in plan.file_paths() {
        let _ = writeln!(detail, "• {}", path.display());
    }
    detail.push_str(tr!(
        "local_history.local_history.changes_made_by_other_agents_or"
    ));
    if plan.shared_changes() > 0 {
        detail.push_str(
            "

",
        );
        detail.push_str(&tr!(
            "local_history.local_history.shared_changes",
            count = plan.shared_changes()
        ));
    }
    if !plan.conflicts().is_empty() {
        detail.push_str(tr!("local_history.local_history.left_as_they_are"));
        detail.push_str(&describe_conflicts(
            plan.conflicts()
                .iter()
                .map(|conflict| (conflict.path.as_path(), &conflict.reason)),
        ));
    }
    detail
}

/// One line per skipped file with its reason.
pub(crate) fn describe_conflicts<'a, R: Display>(
    conflicts: impl IntoIterator<Item = (&'a Path, R)>,
) -> String {
    let mut list = String::new();
    for (path, reason) in conflicts {
        let _ = writeln!(list, "{} — {reason}", path.display());
    }
    list
}

/// Status line and chat note after undoing a turn.
pub(crate) fn undo_summary(outcome: &RevertOutcome) -> String {
    let restored = outcome.restored.len();
    let mut summary = tr_n!(
        "local_history.local_history.undid_this_messages_changes_in_files",
        restored
    );
    if !outcome.late_conflicts.is_empty() {
        summary.push(' ');
        summary.push_str(&tr!(
            "local_history.local_history.late_conflicts",
            count = outcome.late_conflicts.len()
        ));
    }
    summary
}

/// Who or what produced a version, for the history list.
pub(crate) fn entry_title(entry: &TimelineEntry) -> String {
    match (&entry.owner_label, entry.source) {
        (Some(label), VersionSource::Disk) => label.clone(),
        (None, VersionSource::Disk) => {
            String::from(tr!("local_history.local_history.saved_or_changed_on_disk"))
        }
        (_, VersionSource::Baseline) => String::from(tr!(
            "local_history.local_history.before_the_first_recorded_change"
        )),
        (_, VersionSource::Revert) => {
            String::from(tr!("local_history.local_history.agent_changes_undone"))
        }
        (_, VersionSource::Restore) => {
            String::from(tr!("local_history.local_history.earlier_version_restored"))
        }
    }
}

/// `+3 −1`, `deleted`, a note that the changes are unknown, or an empty string.
pub(crate) fn entry_stats(entry: &TimelineEntry) -> String {
    if !entry.exists {
        return String::from("deleted");
    }
    if entry.unreadable {
        return String::from(tr!("local_history.local_history.changes_unknown"));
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
        let day = creso_ui_shared::dates::weekday_day_month(at.date());
        format!("{day} {}", at.strftime("%H:%M"))
    }
}

#[cfg(test)]
mod tests;
