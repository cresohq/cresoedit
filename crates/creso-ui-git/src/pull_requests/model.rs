//! GPUI-free state of the pull request view: loading, selection, per-PR drafts, stale-reply
//! guards, and in-flight actions.

#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use creso_github::{
    CheckState, MergeMethod, PullRequestDetail, PullRequestSummary, ReviewState,
    split_patch_by_file,
};
pub(crate) use creso_ui_shared::view_helpers::Tone;

/// Identifies one pull request in a specific project.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PrKey {
    pub project: PathBuf,
    pub number: u64,
}

impl PrKey {
    pub fn new(project: impl Into<PathBuf>, number: u64) -> Self {
        Self {
            project: project.into(),
            number,
        }
    }
}

/// Kind of in-flight PR action tracked by [`PrViewModel`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionKind {
    /// Comment or review submission (clears an unchanged draft on success).
    DraftSubmit,
    /// Pull request merge (failure offers "Fix and merge with agent").
    Merge,
    /// Preparing a fix worktree and starting its agent chat.
    FixWorktree,
}

/// Identity token binding an asynchronous PR action to the project, PR, and submitted draft
/// that started it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActionToken {
    id: u64,
    pub target: PrKey,
    pub kind: ActionKind,
    /// Exact draft text submitted with a comment or review action, if any.
    pub submitted_draft: Option<String>,
}

/// Outcome of applying a completed [`ActionToken`] to [`PrViewModel`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ActionCompletion {
    /// `true` when the token matched an in-flight action.
    pub applied: bool,
    /// `true` when the live composer belongs to `token.target` and its unchanged submitted draft
    /// was cleared.
    pub clear_editor: bool,
    /// `true` when visible state for the currently displayed project and PR changed.
    pub view_changed: bool,
}

/// A value loaded in the background.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Loadable<T> {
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
    pub const fn ready(&self) -> Option<&T> {
        match self {
            Self::Ready(value) => Some(value),
            Self::Idle | Self::Loading | Self::Failed(_) => None,
        }
    }

    pub const fn is_loading(&self) -> bool {
        matches!(self, Self::Loading)
    }
}

/// Result line under the action bar, bound to the project and PR it describes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    pub target: PrKey,
    pub ok: bool,
    pub text: String,
    /// A merge failed for `target`: offer "Fix and merge with agent".
    pub failed_merge: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct InFlightAction {
    id: u64,
    label: &'static str,
    kind: ActionKind,
}

/// Everything the PR view shows.
#[derive(Debug, Default)]
pub struct PrViewModel {
    project: PathBuf,
    pub list: Loadable<Arc<[PullRequestSummary]>>,
    pub selected: Option<u64>,
    pub detail: Loadable<Arc<PullRequestDetail>>,
    /// Unified diff of the selected PR, loaded with the detail.
    pub diff: Loadable<Arc<str>>,
    notice: Option<Notice>,
    pub merge_method: MergeMethod,
    pub delete_branch: bool,
    /// Unsubmitted comment/review drafts isolated by project and PR number.
    drafts: HashMap<PrKey, String>,
    /// Running action per `(project, PR)` so actions on one PR never affect another.
    in_flight: HashMap<PrKey, InFlightAction>,
    next_action_id: u64,
    refresh_generation: u64,
    list_generation: u64,
    detail_generation: u64,
}

impl PrViewModel {
    /// Creates a model bound to `project`.
    pub fn new(project: impl Into<PathBuf>) -> Self {
        Self {
            project: project.into(),
            ..Self::default()
        }
    }

    /// The project this model currently targets.
    pub fn project(&self) -> &Path {
        &self.project
    }

    /// `true` when the list has not been requested since creation or a project switch.
    pub const fn needs_refresh(&self) -> bool {
        matches!(self.list, Loadable::Idle)
    }

    /// Switches to `project`, invalidating all visible repository state and pending loads while
    /// keeping per-`(project, PR)` drafts and in-flight action tokens isolated.
    ///
    /// Returns `true` when the project changed.
    pub fn set_project(&mut self, project: &Path) -> bool {
        if self.project == project {
            return false;
        }
        self.project = project.to_path_buf();
        self.list = Loadable::Idle;
        self.selected = None;
        self.detail = Loadable::Idle;
        self.diff = Loadable::Idle;
        self.notice = None;
        self.merge_method = MergeMethod::default();
        self.delete_branch = false;
        self.refresh_generation += 1;
        self.list_generation += 1;
        self.detail_generation += 1;
        true
    }

    /// Key of the currently selected PR, if any.
    pub fn selected_key(&self) -> Option<PrKey> {
        self.selected
            .map(|number| PrKey::new(self.project.clone(), number))
    }

    /// `true` when `target` is the currently selected PR of the active project.
    pub fn is_selected(&self, target: &PrKey) -> bool {
        self.selected == Some(target.number) && self.project == target.project
    }

    /// Starts a full refresh (`gh` check and project settings) and returns its generation.
    pub const fn begin_refresh(&mut self) -> u64 {
        self.refresh_generation += 1;
        self.refresh_generation
    }

    /// Applies the remembered merge method of a refresh unless a newer refresh or project switch
    /// happened meanwhile. Returns `true` when the refresh is still current.
    pub const fn apply_refresh(
        &mut self,
        generation: u64,
        merge_method: Option<MergeMethod>,
    ) -> bool {
        if generation != self.refresh_generation {
            return false;
        }
        if let Some(method) = merge_method {
            self.merge_method = method;
        }
        true
    }

    /// Starts a list refresh and returns its generation.
    pub fn begin_list(&mut self) -> u64 {
        self.list_generation += 1;
        if self.list.ready().is_none() {
            self.list = Loadable::Loading;
        }
        self.list_generation
    }

    /// Applies a list reply unless a newer refresh started. Returns `true` when applied.
    pub fn apply_list(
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
    pub fn select(&mut self, number: u64) -> u64 {
        if self.selected != Some(number) {
            self.notice = None;
            self.diff = Loadable::Idle;
        }
        self.selected = Some(number);
        self.detail = Loadable::Loading;
        self.detail_generation += 1;
        self.detail_generation
    }

    /// Back to the list.
    pub fn deselect(&mut self) {
        self.selected = None;
        self.detail = Loadable::Idle;
        self.diff = Loadable::Idle;
        self.notice = None;
        self.detail_generation += 1;
    }

    /// Applies a detail reply unless the selection changed meanwhile.
    pub fn apply_detail(
        &mut self,
        generation: u64,
        result: Result<(PullRequestDetail, Result<String, String>), String>,
    ) -> bool {
        if generation != self.detail_generation {
            return false;
        }
        match result {
            Ok((detail, diff)) => {
                self.detail = Loadable::Ready(Arc::new(detail));
                self.diff =
                    diff.map_or_else(Loadable::Failed, |diff| Loadable::Ready(Arc::from(diff)));
            }
            Err(err) => self.detail = Loadable::Failed(err),
        }
        true
    }

    /// Stores the draft text for the currently selected PR.
    pub fn set_selected_draft(&mut self, text: &str) {
        if let Some(key) = self.selected_key() {
            self.set_draft(&key, text);
        }
    }

    /// Stores the draft text for `key` (empty text removes the saved entry).
    pub fn set_draft(&mut self, key: &PrKey, text: &str) {
        if text.is_empty() {
            self.drafts.remove(key);
        } else {
            self.drafts.insert(key.clone(), text.to_owned());
        }
    }

    /// Saved draft text for the currently selected PR, or `""`.
    pub fn selected_draft(&self) -> &str {
        self.selected_key()
            .as_ref()
            .and_then(|key| self.drafts.get(key))
            .map_or("", String::as_str)
    }

    /// Saved draft text for `key`, or `""`.
    pub fn draft(&self, key: &PrKey) -> &str {
        self.drafts.get(key).map_or("", String::as_str)
    }

    /// Progress label of the action currently running on the selected PR, if any.
    pub fn selected_busy(&self) -> Option<&'static str> {
        let key = self.selected_key()?;
        self.in_flight.get(&key).map(|action| action.label)
    }

    /// Notice belonging to the currently selected PR, if any.
    pub fn selected_notice(&self) -> Option<&Notice> {
        let key = self.selected_key()?;
        self.notice.as_ref().filter(|notice| notice.target == key)
    }

    /// PR numbers in `project` whose fix worktree is currently being prepared.
    pub fn in_flight_fix_prs(&self, project: &Path) -> Vec<u64> {
        self.in_flight
            .iter()
            .filter(|(key, action)| {
                key.project == project && action.kind == ActionKind::FixWorktree
            })
            .map(|(key, _)| key.number)
            .collect()
    }

    /// Marks an action as running on the selected PR and returns its completion token.
    ///
    /// Returns `None` when no PR is selected or an action already runs on that PR.
    pub fn begin_action(
        &mut self,
        label: &'static str,
        kind: ActionKind,
        submitted_draft: Option<String>,
    ) -> Option<ActionToken> {
        let target = self.selected_key()?;
        if self.in_flight.contains_key(&target) {
            return None;
        }
        self.next_action_id += 1;
        let id = self.next_action_id;
        self.in_flight
            .insert(target.clone(), InFlightAction { id, label, kind });
        if self.notice.as_ref().is_some_and(|n| n.target == target) {
            self.notice = None;
        }
        Some(ActionToken {
            id,
            target,
            kind,
            submitted_draft,
        })
    }

    /// Ends the action identified by `token`.
    ///
    /// Clears the saved draft for `token.target` only on success and only when the draft is still
    /// equal to `token.submitted_draft` (preserving subsequent edits). Updates the visible notice
    /// only when `token.target` is still selected, so a delayed failed merge never offers "Fix
    /// and merge" for another PR.
    pub fn finish_action(
        &mut self,
        token: &ActionToken,
        result: Result<String, String>,
    ) -> ActionCompletion {
        let matched = self
            .in_flight
            .get(&token.target)
            .is_some_and(|active| active.id == token.id);
        if !matched {
            return ActionCompletion {
                applied: false,
                clear_editor: false,
                view_changed: false,
            };
        }
        self.in_flight.remove(&token.target);
        let is_current = self.is_selected(&token.target);

        let clear_editor = if result.is_ok()
            && let Some(submitted) = token.submitted_draft.as_deref()
            && self.draft(&token.target) == submitted
        {
            self.drafts.remove(&token.target);
            is_current
        } else {
            false
        };

        if is_current {
            let failed_merge = token.kind == ActionKind::Merge && result.is_err();
            self.notice = Some(match result {
                Ok(text) => Notice {
                    target: token.target.clone(),
                    ok: true,
                    text,
                    failed_merge: false,
                },
                Err(text) => Notice {
                    target: token.target.clone(),
                    ok: false,
                    text,
                    failed_merge,
                },
            });
        }

        ActionCompletion {
            applied: true,
            clear_editor,
            view_changed: is_current,
        }
    }

    /// Sets the visible notice only if `target` is still the selected PR of the active project.
    /// Never clears or overwrites another PR's notice or in-flight action.
    pub fn set_notice_for(&mut self, target: &PrKey, result: Result<String, String>) -> bool {
        if !self.is_selected(target) {
            return false;
        }
        self.notice = Some(match result {
            Ok(text) => Notice {
                target: target.clone(),
                ok: true,
                text,
                failed_merge: false,
            },
            Err(text) => Notice {
                target: target.clone(),
                ok: false,
                text,
                failed_merge: false,
            },
        });
        true
    }

    /// The selected PR's list entry or detail summary.
    pub fn selected_summary(&self) -> Option<&PullRequestSummary> {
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
    pub fn file_patch(&self, path: &str) -> Option<String> {
        let diff = self.diff.ready()?;
        split_patch_by_file(diff)
            .into_iter()
            .find(|file| file.path == path)
            .map(|file| file.patch)
    }
}

/// Badges shown on a list row and in the detail header.
pub fn summary_badges(pr: &PullRequestSummary) -> Vec<(&'static str, Tone)> {
    let mut badges = Vec::new();
    if pr.is_draft {
        badges.push((tr!("git.pull_requests.draft"), Tone::Neutral));
    }
    let checks = match pr.checks {
        CheckState::None => None,
        CheckState::Pending => Some(Tone::Warning),
        CheckState::Passing => Some(Tone::Success),
        CheckState::Failing => Some(Tone::Danger),
    };
    if let Some(tone) = checks {
        badges.push((creso_i18n::library_text(pr.checks.label()), tone));
    }
    if let Some(label) = pr.review.label().map(creso_i18n::library_text) {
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
pub fn short_date(iso: &str) -> &str {
    iso.get(..10).unwrap_or(iso)
}
