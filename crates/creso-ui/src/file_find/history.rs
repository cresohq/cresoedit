//! Up/Down history of the Find in File fields.
//!
//! The entries are shared by every file of the project and saved with its session
//! ([`creso_projects::ProjectSearchSession`]); each find bar keeps its own browse cursors.
//! Values are recorded when they are used (a search step, a replace, or closing the bar),
//! never per keystroke.

use creso_core::DocumentId;
use creso_kit::component::input::InputState;
use creso_kit::{App, Context, Entity, Focusable as _, Window};

use super::FileFind;
use crate::workspace::CresoWorkspace;
use crate::workspace::input_history::FieldHistoryCursor;
use crate::workspace::search_history::{record_history_entry, step_history};

/// Remembered Find in File values of the project (newest last).
#[derive(Debug, Clone, Default)]
pub(crate) struct FileFindHistory {
    pub(crate) query: Vec<String>,
    pub(crate) replacement: Vec<String>,
}

impl FileFindHistory {
    const fn entries_mut(&mut self, field: FindField) -> &mut Vec<String> {
        match field {
            FindField::Query => &mut self.query,
            FindField::Replacement => &mut self.replacement,
        }
    }
}

/// A Find in File field with its own history.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum FindField {
    Query,
    Replacement,
}

/// Up/Down browse cursors of one find bar.
#[derive(Debug, Default)]
pub(super) struct FileFindHistoryNav {
    query: FieldHistoryCursor,
    replacement: FieldHistoryCursor,
}

impl FileFindHistoryNav {
    const fn cursor_mut(&mut self, field: FindField) -> &mut FieldHistoryCursor {
        match field {
            FindField::Query => &mut self.query,
            FindField::Replacement => &mut self.replacement,
        }
    }

    /// Ends browsing in `field` after the user edited it.
    pub(super) fn abandon_browse(&mut self, field: FindField) {
        self.cursor_mut(field).abandon_browse();
    }
}

impl FileFind {
    const fn input(&self, field: FindField) -> &Entity<InputState> {
        match field {
            FindField::Query => &self.query,
            FindField::Replacement => &self.replacement,
        }
    }

    fn focused_field(&self, window: &Window, cx: &App) -> Option<FindField> {
        [FindField::Query, FindField::Replacement]
            .into_iter()
            .find(|field| self.input(*field).focus_handle(cx).is_focused(window))
    }
}

/// Remembers what `fields` of the find bar in `id` hold, after they were used.
pub(super) fn remember(
    ws: &mut CresoWorkspace,
    id: DocumentId,
    fields: &[FindField],
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let Some(find) = ws.editors.get_mut(&id).and_then(|slot| slot.find.as_mut()) else {
        return;
    };
    let mut changed = false;
    for &field in fields {
        let value = find.input(field).read(cx).value();
        changed |= record_history_entry(
            ws.search.file_find_history.entries_mut(field),
            find.history_nav.cursor_mut(field),
            &value,
        );
    }
    if changed && ws.explorer.tree.is_some() {
        ws.save_active_project_session(cx);
    }
}

/// Arrow Up (`older`) / Down in a field of the find bar in `id`: shows an older or newer
/// entry of that field's history, or the draft again past the newest one.
///
/// Returns `false` when no field of the bar has the focus, so the key goes on.
pub(super) fn navigate(
    ws: &mut CresoWorkspace,
    id: DocumentId,
    older: bool,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) -> bool {
    let Some(find) = ws.editors.get_mut(&id).and_then(|slot| slot.find.as_mut()) else {
        return false;
    };
    let Some(field) = find.focused_field(window, cx) else {
        return false;
    };
    let input = find.input(field).clone();
    let current = input.read(cx).value();
    let entries = ws.search.file_find_history.entries_mut(field);
    let cursor = find.history_nav.cursor_mut(field);
    let Some(value) = step_history(entries, cursor, &current, older) else {
        return true;
    };
    input.update(cx, |state, cx| {
        state.set_value(value.clone(), window, cx);
        state.select_all(window, cx);
    });
    // `set_value` sends no change event, so search for the shown query here.
    if field == FindField::Query {
        ws.change_find_query(id, &value, None, cx);
    }
    cx.notify();
    true
}
