//! Up/Down history of the terminal find bar, shared by every terminal tab.
//!
//! The entries live in the view and are saved with the project session through
//! `workspace_bridge.rs`. A query is recorded when it is used (a match step or closing the
//! bar), never per keystroke; with the bar closed, nothing here runs.

use gpui_kit::{Context, Focusable as _, Window};

use super::super::{TerminalView, TerminalViewEvent};
use crate::workspace::search_history::{record_history_entry, step_history};

impl TerminalView {
    /// Remembered queries (newest last).
    pub(crate) fn find_history(&self) -> &[String] {
        &self.find_history
    }

    /// Replaces the remembered queries with the opened project's.
    pub(crate) fn set_find_history(&mut self, entries: Vec<String>) {
        self.find_history = entries;
        if let Some(find) = self.find.as_mut() {
            find.history_cursor.abandon_browse();
        }
    }

    /// Remembers the open bar's query and asks the workspace to save it when the list changed.
    pub(super) fn remember_find_query(&mut self, cx: &mut Context<'_, Self>) {
        let Some(find) = self.find.as_mut() else {
            return;
        };
        if record_history_entry(
            &mut self.find_history,
            &mut find.history_cursor,
            &find.query_text,
        ) {
            cx.emit(TerminalViewEvent::FindHistoryChanged);
        }
    }

    /// Ends browsing after the user edited the query.
    pub(super) fn abandon_find_browse(&mut self) {
        if let Some(find) = self.find.as_mut() {
            find.history_cursor.abandon_browse();
        }
    }

    /// Arrow Up (`older`) / Down in the query field: shows an older or newer query, or the
    /// draft again past the newest one, and searches for it.
    ///
    /// Returns `false` when the field does not have the focus, so the key goes on.
    pub(super) fn navigate_find_history(
        &mut self,
        older: bool,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> bool {
        let Some(find) = self.find.as_mut() else {
            return false;
        };
        if !find.query.focus_handle(cx).is_focused(window) {
            return false;
        }
        let Some(value) = step_history(
            &self.find_history,
            &mut find.history_cursor,
            &find.query_text,
            older,
        ) else {
            return true;
        };
        find.query.update(cx, |input, cx| {
            input.set_value(value.clone(), window, cx);
            input.select_all(window, cx);
        });
        // `set_value` sends no change event, so search for the shown query here.
        find.query_text = value;
        self.start_find_search(true, None, cx);
        cx.notify();
        true
    }
}
