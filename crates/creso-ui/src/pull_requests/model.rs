//! GPUI-free state of the pull request view: loading, selection, stale-reply guards, and the
//! action in flight.

#[cfg(test)]
mod tests;

use std::sync::Arc;

use creso_github::{
    CheckState, MergeMethod, PullRequestDetail, PullRequestSummary, ReviewState,
    split_patch_by_file,
};

/// A value loaded in the background.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) enum Loadable<T> {
    /// Nothing requested yet.
    #[default]
    Idle,
    /// Request in flight.
    Loading,
    /// Loaded.
    Ready(T),
    /// Failed with a message.
    Failed(String),
}

impl<T> Loadable<T> {
    pub(crate) const fn ready(&self) -> Option<&T> {
        match self {
            Self::Ready(value) => Some(value),
            Self::Idle | Self::Loading | Self::Failed(_) => None,
        }
    }

    pub(crate) const fn is_loading(&self) -> bool {
        matches!(self, Self::Loading)
    }
}

/// Result line under the action bar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Notice {
    pub(crate) ok: bool,
    pub(crate) text: String,
    /// A merge failed: offer "Fix and merge with agent".
    pub(crate) failed_merge: bool,
}

/// Colors a badge uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tone {
    Neutral,
    Success,
    Warning,
    Danger,
}

/// Everything the PR view shows.
#[derive(Debug, Default)]
pub(crate) struct PrViewModel {
    pub(crate) list: Loadable<Arc<[PullRequestSummary]>>,
    pub(crate) selected: Option<u64>,
    pub(crate) detail: Loadable<Arc<PullRequestDetail>>,
    /// Unified diff of the selected PR, loaded with the detail.
    pub(crate) diff: Option<Arc<str>>,
    /// Label of the action in flight (one at a time).
    pub(crate) busy: Option<&'static str>,
    pub(crate) notice: Option<Notice>,
    pub(crate) merge_method: MergeMethod,
    pub(crate) delete_branch: bool,
    list_generation: u64,
    detail_generation: u64,
}

impl PrViewModel {
    /// Starts a list refresh and returns its generation.
    pub(crate) fn begin_list(&mut self) -> u64 {
        self.list_generation += 1;
        if self.list.ready().is_none() {
            self.list = Loadable::Loading;
        }
        self.list_generation
    }

    /// Applies a list reply unless a newer refresh started. Returns `true` when applied.
    pub(crate) fn apply_list(
        &mut self,
        generation: u64,
        result: Result<Vec<PullRequestSummary>, String>,
    ) -> bool {
        if generation != self.list_generation {
            return false;
        }
        self.list = match result {
            Ok(prs) => Loadable::Ready(prs.into()),
            Err(err) => Loadable::Failed(err),
        };
        true
    }

    /// Selects a PR and returns the detail generation to load it with.
    pub(crate) fn select(&mut self, number: u64) -> u64 {
        if self.selected != Some(number) {
            self.notice = None;
            self.diff = None;
        }
        self.selected = Some(number);
        self.detail = Loadable::Loading;
        self.detail_generation += 1;
        self.detail_generation
    }

    /// Back to the list.
    pub(crate) fn deselect(&mut self) {
        self.selected = None;
        self.detail = Loadable::Idle;
        self.diff = None;
        self.notice = None;
        self.detail_generation += 1;
    }

    /// Applies a detail reply unless the selection changed meanwhile.
    pub(crate) fn apply_detail(
        &mut self,
        generation: u64,
        result: Result<(PullRequestDetail, Option<String>), String>,
    ) -> bool {
        if generation != self.detail_generation {
            return false;
        }
        match result {
            Ok((detail, diff)) => {
                self.detail = Loadable::Ready(Arc::new(detail));
                self.diff = diff.map(Arc::from);
            }
            Err(err) => self.detail = Loadable::Failed(err),
        }
        true
    }

    /// Marks an action as running. Returns `false` while another action runs.
    pub(crate) fn begin_action(&mut self, label: &'static str) -> bool {
        if self.busy.is_some() {
            return false;
        }
        self.busy = Some(label);
        self.notice = None;
        true
    }

    /// Ends the running action with a success or error line.
    pub(crate) fn finish_action(&mut self, result: Result<String, String>) {
        self.finish(result, false);
    }

    /// Ends a merge; a failure offers to let an agent fix and merge the PR.
    pub(crate) fn finish_merge(&mut self, result: Result<String, String>) {
        self.finish(result, true);
    }

    fn finish(&mut self, result: Result<String, String>, merge: bool) {
        self.busy = None;
        self.notice = Some(match result {
            Ok(text) => Notice {
                ok: true,
                text,
                failed_merge: false,
            },
            Err(text) => Notice {
                ok: false,
                text,
                failed_merge: merge,
            },
        });
    }

    /// The selected PR's list entry or detail summary.
    pub(crate) fn selected_summary(&self) -> Option<&PullRequestSummary> {
        let number = self.selected?;
        self.detail
            .ready()
            .map(|detail| &detail.summary)
            .filter(|summary| summary.number == number)
            .or_else(|| {
                self.list
                    .ready()
                    .and_then(|prs| prs.iter().find(|pr| pr.number == number))
            })
    }

    /// One file's patch from the loaded diff.
    pub(crate) fn file_patch(&self, path: &str) -> Option<String> {
        let diff = self.diff.as_deref()?;
        split_patch_by_file(diff)
            .into_iter()
            .find(|file| file.path == path)
            .map(|file| file.patch)
    }
}

/// Badges shown on a list row and in the detail header.
pub(crate) fn summary_badges(pr: &PullRequestSummary) -> Vec<(&'static str, Tone)> {
    let mut badges = Vec::new();
    if pr.is_draft {
        badges.push(("Draft", Tone::Neutral));
    }
    let checks = match pr.checks {
        CheckState::None => None,
        CheckState::Pending => Some(Tone::Warning),
        CheckState::Passing => Some(Tone::Success),
        CheckState::Failing => Some(Tone::Danger),
    };
    if let Some(tone) = checks {
        badges.push((pr.checks.label(), tone));
    }
    if let Some(label) = pr.review.label() {
        let tone = match pr.review {
            ReviewState::Approved => Tone::Success,
            ReviewState::ChangesRequested => Tone::Danger,
            ReviewState::ReviewRequired | ReviewState::None => Tone::Neutral,
        };
        badges.push((label, tone));
    }
    badges
}

/// `2026-12-05T10:00:00Z` → `2026-12-05`.
pub(crate) fn short_date(iso: &str) -> &str {
    iso.get(..10).unwrap_or(iso)
}
