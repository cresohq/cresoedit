//! Commit message history navigation for the focused repository's input.

use creso_ui_shared::localized_input::LocalizedPlaceholder as _;
use std::path::Path;

use gpui_kit::component::input::{BufferPoint, RopeExt as _, TextareaState};
use gpui_kit::{AppContext as _, Context, Entity, Focusable as _, Window};

use super::CresoWorkspace;
use crate::app_state;

/// Cap shared with [`creso_projects::ProjectStore`] commit-message history.
const MAX_COMMIT_HISTORY: usize = 50;

/// Builds ↑/↓ history (newest last) for one repository.
///
/// Remembered CresoEdit commit messages win; unique subjects from this repo's
/// already-loaded git log fill gaps so ↑ still works when `projects.toml` has
/// no history yet (or after upgrading). Never mixes in other projects.
pub(crate) fn build_commit_message_history(
    stored: &[String],
    git_subjects_newest_first: &[String],
    max: usize,
) -> Vec<String> {
    let mut out = Vec::new();
    for subject in git_subjects_newest_first.iter().rev() {
        let trimmed = subject.trim();
        if trimmed.is_empty() {
            continue;
        }
        if out.iter().any(|entry| entry == trimmed) {
            continue;
        }
        out.push(trimmed.to_owned());
    }
    for message in stored {
        let trimmed = message.trim_end();
        if trimmed.is_empty() {
            continue;
        }
        out.retain(|entry| entry != trimmed);
        out.push(trimmed.to_owned());
    }
    let excess = out.len().saturating_sub(max);
    if excess > 0 {
        out.drain(..excess);
    }
    out
}

impl CresoWorkspace {
    pub(super) fn create_git_commit_input(
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> Entity<TextareaState> {
        cx.new(|cx| {
            TextareaState::new(window, cx)
                .localized_placeholder(|| tr!("git.git_commit_history.commit_message"), window, cx)
                .auto_grow(1, 6)
        })
    }

    /// Subjects from the already-loaded git history panel for `repo_root` (newest first).
    fn git_log_subjects_for_root(&self, repo_root: &Path) -> Vec<String> {
        let nodes: &[creso_git::CommitNode] = if self.is_root_git_repo(repo_root) {
            self.git.history.as_slice()
        } else if let Some(sub) = self
            .git
            .submodules
            .iter()
            .find(|sub| sub.repo.root() == repo_root)
        {
            sub.history.as_slice()
        } else {
            &[]
        };
        nodes
            .iter()
            .map(|node| node.subject.trim())
            .filter(|subject| !subject.is_empty())
            .map(ToOwned::to_owned)
            .collect()
    }

    /// Empties the commit box after `sent` was committed. A message typed while the commit ran
    /// (hooks can take a while) is the next one and stays.
    pub(super) fn clear_sent_commit_message(
        &self,
        repo_root: &Path,
        sent: &str,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(input) = self.git_commit_input_for_root(repo_root) else {
            return;
        };
        if input.read(cx).value().as_ref() == sent {
            input
                .clone()
                .update(cx, |input, cx| input.set_value("", window, cx));
        }
    }

    /// Returns whether the arrow key recalled a message or restored the draft.
    pub(crate) fn navigate_git_commit_history(
        &mut self,
        repo_root: &Path,
        older: bool,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> bool {
        let Some(input) = self.git_commit_input_for_root(repo_root).cloned() else {
            return false;
        };
        let state = input.read(cx);
        if !state.focus_handle(cx).is_focused(window) {
            return false;
        }

        // Let ordinary cursor movement work within wrapped or multiline messages.
        let display = state.display_map();
        let point = state.text().offset_to_point(state.cursor());
        let row = display
            .buffer_pos_to_display_pos(BufferPoint::new(point.row, point.column))
            .row;
        let edge = if older {
            0
        } else {
            display.display_row_count().saturating_sub(1)
        };
        if row != edge {
            return false;
        }

        let stored = app_state::project_store(cx)
            .commit_messages(repo_root)
            .to_vec();
        let git_subjects = self.git_log_subjects_for_root(repo_root);
        let entries = build_commit_message_history(&stored, &git_subjects, MAX_COMMIT_HISTORY);
        let current = state.value();
        let cursor = self
            .git
            .commit_history_nav
            .entry(repo_root.to_path_buf())
            .or_default();
        cursor.abandon_if_changed(&entries, current.as_ref());
        let value = if older {
            cursor.older(&entries, current.as_ref())
        } else {
            cursor.newer(&entries)
        };
        let Some(value) = value else {
            return false;
        };
        input.update(cx, |state, cx| {
            state.set_value(value, window, cx);
            if !older {
                let end = state.text().offset_to_position(state.text().len());
                state.set_cursor_position(end, window, cx);
            }
        });
        true
    }
}

#[cfg(test)]
mod tests {
    use super::build_commit_message_history;

    #[test]
    fn prefers_stored_messages_and_fills_from_git_log() {
        let stored = vec!["Creso only".into(), "Also in git".into()];
        let git = vec![
            "Also in git".into(),
            "Older git".into(),
            "Oldest git".into(),
        ];
        let history = build_commit_message_history(&stored, &git, 50);
        assert_eq!(
            history,
            vec![
                "Oldest git".to_owned(),
                "Older git".to_owned(),
                "Creso only".to_owned(),
                "Also in git".to_owned(),
            ]
        );
    }

    #[test]
    fn git_log_alone_works_when_store_empty() {
        let git = vec!["Newest".into(), "Mid".into(), "Oldest".into()];
        let history = build_commit_message_history(&[], &git, 50);
        assert_eq!(
            history,
            vec!["Oldest".to_owned(), "Mid".to_owned(), "Newest".to_owned(),]
        );
    }

    #[test]
    fn respects_max_keeping_newest() {
        // `git` is newest-first (as from `git log`); history is newest-last.
        let git = vec!["N3".into(), "N2".into(), "N1".into(), "N0".into()];
        let history = build_commit_message_history(&[], &git, 2);
        assert_eq!(history, vec!["N2".to_owned(), "N3".to_owned()]);
    }
}
