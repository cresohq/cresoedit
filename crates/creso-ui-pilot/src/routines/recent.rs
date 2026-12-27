//! What the Remote Companion asked for recently, so a request the phone repeats after a lost
//! answer has its effect only once.

use std::collections::VecDeque;

/// Most entries kept; the oldest is dropped first. A phone repeats within seconds.
const MAX_ENTRIES: usize = 64;

/// Recent requests of one project.
#[derive(Debug, Default)]
pub(super) struct RecentRequests {
    /// Routines created remotely, with the version that was saved last by the same form.
    created: VecDeque<(String, String)>,
    /// Runs started remotely: routine and request ID.
    runs: VecDeque<(String, String)>,
}

impl RecentRequests {
    /// The version the form that created routine `id` saved last, if it was created remotely.
    pub(super) fn created_version(&self, id: &str) -> Option<&str> {
        self.created
            .iter()
            .find(|(created, _)| created == id)
            .map(|(_, version)| version.as_str())
    }

    /// Remembers that a form created routine `id`, or saved it again, as `version`.
    pub(super) fn note_created(&mut self, id: &str, version: String) {
        self.created.retain(|(created, _)| created != id);
        push(&mut self.created, (id.to_owned(), version));
    }

    /// `true` when request `request_id` already started a run of routine `id`.
    pub(super) fn has_run(&self, id: &str, request_id: &str) -> bool {
        self.runs
            .iter()
            .any(|(routine, request)| routine == id && request == request_id)
    }

    /// Remembers that request `request_id` started a run of routine `id`.
    pub(super) fn note_run(&mut self, id: &str, request_id: String) {
        push(&mut self.runs, (id.to_owned(), request_id));
    }
}

fn push(entries: &mut VecDeque<(String, String)>, entry: (String, String)) {
    if entries.len() >= MAX_ENTRIES {
        entries.pop_front();
    }
    entries.push_back(entry);
}

#[cfg(test)]
mod tests {
    use super::{MAX_ENTRIES, RecentRequests};

    #[test]
    fn a_form_is_remembered_with_its_newest_version() {
        let mut recent = RecentRequests::default();
        assert_eq!(recent.created_version("r1"), None);
        recent.note_created("r1", String::from("a"));
        recent.note_created("r1", String::from("b"));
        assert_eq!(recent.created_version("r1"), Some("b"));
    }

    #[test]
    fn runs_are_known_per_routine_and_only_the_newest_are_kept() {
        let mut recent = RecentRequests::default();
        recent.note_run("r1", String::from("x"));
        assert!(recent.has_run("r1", "x"));
        assert!(!recent.has_run("r2", "x"));
        for index in 0..MAX_ENTRIES {
            recent.note_run("r1", index.to_string());
        }
        assert!(!recent.has_run("r1", "x"));
        assert!(recent.has_run("r1", "0"));
    }
}
