//! The workspace side of table views: creating them for CSV and TSV tabs while the Creso
//! Tables extension is on, switching between grid and text, focus, and text replaced without
//! edit events.

use creso_core::DocumentId;
use creso_core::table::{is_delimited_path, path_delimiter};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::{
    AnyElement, AppContext as _, Context, FocusHandle, Focusable as _, IntoElement as _,
    ParentElement as _, StyleRefinement, Styled as _, Window, div,
};

use super::{TableView, TableViewEvent};
use crate::workspace::CresoWorkspace;
use crate::workspace::render_cx::RenderCx;

/// Whether the Creso Tables extension is installed and enabled.
pub(crate) const fn tables_enabled(ws: &CresoWorkspace) -> bool {
    ws.extensions.tables.enabled()
}

/// Turns table views on or off after the extension inventory loaded or changed. Turning
/// them on creates a view for every open CSV or TSV tab; turning them off drops them, and
/// the tabs show their text again.
pub(crate) fn sync_extension(
    ws: &mut CresoWorkspace,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let enabled = ws.extensions.tables_installed();
    if !ws.extensions.tables.set_enabled(enabled) {
        return;
    }
    if enabled {
        let open: Vec<DocumentId> = ws.editors.keys().copied().collect();
        for doc_id in open {
            attach(ws, doc_id, false, window, cx);
        }
    }
    if let Some(active) = ws.active_focused_doc_id()
        && ws.editors.contains_key(&active)
    {
        ws.focus_active_editor(window, cx);
    }
    cx.notify();
}

/// Creates the table view of a CSV or TSV tab whose editor was just created (nothing is
/// parsed until the grid is drawn). Does nothing for other tabs or without the extension.
pub(crate) fn attach(
    ws: &mut CresoWorkspace,
    doc_id: DocumentId,
    focus: bool,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    if !ws.extensions.tables.enabled() {
        return;
    }
    let Some(doc) = ws.tabs.document(doc_id) else {
        return;
    };
    let Some(path) = doc.path().filter(|path| is_delimited_path(path)) else {
        return;
    };
    if !doc.can_edit_text() {
        return;
    }
    let hint = path_delimiter(path);
    let Some(editor) = ws.editors.get(&doc_id).map(|slot| slot.state.clone()) else {
        return;
    };
    let current = ws.extensions.tables.view(doc_id);
    if current.is_some_and(|view| view.read(cx).editor() == &editor) {
        return;
    }
    let rope = editor.read(cx).text().clone();
    let shown = !ws.extensions.tables.is_text_mode(doc_id);
    let view = cx.new(|cx| {
        let mut view = TableView::new(doc_id, editor, rope, hint, cx);
        view.set_shown(shown, cx);
        view
    });
    let subscription = cx.subscribe_in(
        &view,
        window,
        move |ws, _, event: &TableViewEvent, window, cx| match event {
            TableViewEvent::ShowText => set_text_mode(ws, doc_id, true, window, cx),
        },
    );
    ws.extensions
        .tables
        .insert(doc_id, view.clone(), subscription);
    if focus && shown {
        let handle = view.read(cx).focus_handle(cx);
        handle.focus(window, cx);
    }
}

/// The grid of a tab that shows it, reused between frames unless it changed.
pub(crate) fn render_document(ws: &CresoWorkspace, doc_id: DocumentId) -> Option<AnyElement> {
    let view = ws.extensions.tables.grid(doc_id)?;
    Some(
        view.clone()
            .cached(StyleRefinement::default().size_full())
            .into_any_element(),
    )
}

/// The focus handle of a tab that shows its grid.
pub(crate) fn grid_focus(
    ws: &CresoWorkspace,
    doc_id: DocumentId,
    cx: &gpui_kit::App,
) -> Option<FocusHandle> {
    if let Some(view) = ws.extensions.custom_editors.view(doc_id) {
        return Some(view.read(cx).focus_handle(cx));
    }
    Some(ws.extensions.tables.grid(doc_id)?.read(cx).focus_handle(cx))
}

/// Whether the keyboard focus is in tab `doc_id`, whose view focuses `handle`. Grid, hex,
/// and workbook views also count their fields above the grid (find, filter, go to offset),
/// which sit outside `handle`; a click in the pane must not take the focus out of them.
pub(crate) fn tab_holds_focus(
    ws: &CresoWorkspace,
    doc_id: DocumentId,
    handle: &FocusHandle,
    window: &Window,
    cx: &gpui_kit::App,
) -> bool {
    if let Some(view) = ws.extensions.custom_editors.view(doc_id) {
        return view.read(cx).holds_focus(window, cx);
    }
    if let Some(view) = ws.extensions.tables.grid(doc_id) {
        return view.read(cx).holds_focus(window, cx);
    }
    if let Some(view) = ws.extensions.workbooks.view(doc_id) {
        return view.read(cx).holds_focus(window, cx);
    }
    handle.contains_focused(window, cx)
}

/// Undo or redo that reached the workspace (Edit menu) on a tab that shows its grid: undoes
/// the text there instead of focusing the hidden text editor. `false` for other tabs.
pub(crate) fn undo_in_grid(
    ws: &CresoWorkspace,
    redo: bool,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) -> bool {
    let Some(view) = ws
        .active_focused_doc_id()
        .and_then(|doc_id| ws.extensions.tables.grid(doc_id))
    else {
        return false;
    };
    view.update(cx, |view, cx| view.undo(redo, window, cx));
    true
}

/// The bar above the text editor of a CSV or TSV tab in text mode, with the way back to
/// the grid. `None` for every other tab and without the extension.
pub(crate) fn render_text_mode_bar(
    ws: &CresoWorkspace,
    doc_id: DocumentId,
    cx: &RenderCx<'_>,
) -> Option<AnyElement> {
    let tables = &ws.extensions.tables;
    if tables.view(doc_id).is_none() || !tables.is_text_mode(doc_id) {
        return None;
    }
    let theme = cx.theme();
    Some(
        div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap_2()
            .px_2()
            .py_0p5()
            .border_b_1()
            .border_color(theme.border)
            .text_xs()
            .text_color(theme.muted_foreground)
            .child(div().flex_1().child("Editing as text"))
            .child(
                Button::new(("table-show-grid", doc_id.raw()))
                    .xsmall()
                    .ghost()
                    .label("Show as Table")
                    .on_click(cx.listener(move |ws, _, window, cx| {
                        set_text_mode(ws, doc_id, false, window, cx);
                    })),
            )
            .into_any_element(),
    )
}

/// Switches the active CSV or TSV tab between its grid and its text (command palette).
pub(crate) fn show_table_for_active(
    ws: &mut CresoWorkspace,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let Some(doc_id) = ws.active_focused_doc_id() else {
        return;
    };
    if ws.extensions.tables.view(doc_id).is_none() {
        ws.set_error("Only CSV and TSV files open as a table.");
        cx.notify();
        return;
    }
    let text = !ws.extensions.tables.is_text_mode(doc_id);
    set_text_mode(ws, doc_id, text, window, cx);
}

/// Shows the tab's text editor (`text`) or its grid, and focuses it.
pub(crate) fn set_text_mode(
    ws: &mut CresoWorkspace,
    doc_id: DocumentId,
    text: bool,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    ws.extensions.tables.set_text_mode(doc_id, text);
    if let Some(view) = ws.extensions.tables.view(doc_id) {
        view.update(cx, |view, cx| {
            if text {
                view.commit_edit(None, false, window, cx);
            }
            view.set_shown(!text, cx);
        });
    }
    if ws.active_focused_doc_id() == Some(doc_id) {
        ws.focus_active_editor(window, cx);
    }
    cx.notify();
}

/// The text of `doc_id` was replaced without edit events: its grid reads it again.
pub(crate) fn text_replaced(
    ws: &CresoWorkspace,
    doc_id: DocumentId,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let Some(view) = ws.extensions.tables.view(doc_id) else {
        return;
    };
    let rope = view.read(cx).editor().read(cx).text().clone();
    view.update(cx, |view, cx| view.text_replaced(rope, cx));
}
