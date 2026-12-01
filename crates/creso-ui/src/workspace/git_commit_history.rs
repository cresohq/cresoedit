//! Commit message history navigation for the focused repository's input.

use std::path::Path;

use gpui_kit::component::input::{BufferPoint, RopeExt as _, TextareaState};
use gpui_kit::{AppContext as _, Context, Entity, Focusable as _, Window};

use super::CresoWorkspace;
use crate::app_state;

impl CresoWorkspace {
    pub(super) fn create_git_commit_input(
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> Entity<TextareaState> {
        cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder("Commit message…")
                .auto_grow(1, 6)
        })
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

        let entries = app_state::project_store(cx).commit_messages(repo_root);
        let current = state.value();
        let cursor = self
            .git_commit_history_nav
            .entry(repo_root.to_path_buf())
            .or_default();
        cursor.abandon_if_changed(entries, current.as_ref());
        let value = if older {
            cursor.older(entries, current.as_ref())
        } else {
            cursor.newer(entries)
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
