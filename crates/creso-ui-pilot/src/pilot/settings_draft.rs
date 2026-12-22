//! Merging an edited copy of the Pilot settings into the live ones.

use creso_pilot::PilotSettings;

/// Edits of the Pilot settings that were not saved yet.
pub(crate) struct UnsavedSettings {
    /// The settings the draft started from.
    pub(super) original: PilotSettings,
    pub(super) draft: PilotSettings,
}

/// `live` with the fields that differ between `old` (where the draft started) and `draft`.
/// Everything else keeps its live value, so an older form never undoes a newer change.
pub(super) fn merge_draft(
    mut live: PilotSettings,
    old: &PilotSettings,
    draft: PilotSettings,
) -> PilotSettings {
    if draft.pickup_label != old.pickup_label {
        live.pickup_label = draft.pickup_label;
    }
    if draft.base_branch != old.base_branch {
        live.base_branch = draft.base_branch;
    }
    if draft.finish != old.finish {
        live.finish = draft.finish;
    }
    if draft.merged_remote_branch != old.merged_remote_branch {
        live.merged_remote_branch = draft.merged_remote_branch;
    }
    if draft.providers != old.providers {
        live.providers = draft.providers;
    }
    if draft.retry_minutes != old.retry_minutes {
        live.retry_minutes = draft.retry_minutes;
    }
    // The variables and the template they came from are saved together.
    if draft.env != old.env || draft.template != old.template {
        live.env = draft.env;
        live.template = draft.template;
    }
    if draft.max_parallel != old.max_parallel {
        live.max_parallel = draft.max_parallel;
    }
    if draft.checks_one_at_a_time != old.checks_one_at_a_time {
        live.checks_one_at_a_time = draft.checks_one_at_a_time;
    }
    if draft.notifications != old.notifications {
        live.notifications = draft.notifications;
    }
    if old.full_auto_confirmed && !draft.full_auto_confirmed {
        live.full_auto_confirmed = false;
    }
    live
}

#[cfg(test)]
mod tests {
    use creso_pilot::{EnvVar, PilotSettings};

    use super::merge_draft;

    #[test]
    fn stale_form_cannot_grant_consent() {
        let old = PilotSettings {
            full_auto_confirmed: true,
            ..PilotSettings::default()
        };
        let live = PilotSettings {
            retry_minutes: 42,
            ..PilotSettings::default()
        };
        let mut draft = old.clone();
        draft.notifications = !old.notifications;
        let saved = merge_draft(live, &old, draft);
        assert!(!saved.full_auto_confirmed);
        assert_eq!(saved.retry_minutes, 42);
        assert_ne!(saved.notifications, old.notifications);
    }

    #[test]
    fn an_open_draft_follows_other_changes_and_keeps_its_edits() {
        let old = PilotSettings::default();
        let mut draft = old.clone();
        draft.retry_minutes = 9;
        let live = PilotSettings {
            pickup_label: "bug".to_owned(),
            retry_minutes: 7,
            env: EnvVar::parse_lines("A=1"),
            full_auto_confirmed: true,
            ..PilotSettings::default()
        };
        let draft = merge_draft(live.clone(), &old, draft);
        assert_eq!(draft.pickup_label, "bug");
        assert_eq!(draft.env, live.env);
        assert_eq!(draft.retry_minutes, 9, "the edit wins");
        assert!(draft.full_auto_confirmed);
        // Merging an unedited draft changes nothing.
        assert_eq!(merge_draft(live.clone(), &live, live.clone()), live);
    }
}
