//! The Problems list: every problem that language tools report for open files, opened from the
//! command palette. Rows are collected when it opens and again when a report arrives while it is
//! open; nothing runs while it is closed.

use std::path::PathBuf;
use std::sync::Arc;

use creso_core::DocumentId;
use creso_extension_api::language::Severity;
use gpui_kit::component::input::RopeExt as _;
use gpui_kit::{Action, AppContext as _, Context, Window};

use super::problems_view::ProblemsEvent;
pub(crate) use super::problems_view::ProblemsView;
use crate::modals::ActiveModal;
use crate::workspace::CresoWorkspace;

/// Opens the Problems list.
#[derive(Action, Clone, Default, PartialEq, Eq)]
#[action(namespace = creso, no_json)]
pub(crate) struct ShowProblems;

/// One problem in the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ProblemRow {
    pub(crate) doc_id: DocumentId,
    pub(crate) path: PathBuf,
    /// File name shown in the row.
    pub(crate) file: String,
    /// One-based line and column of the start.
    pub(crate) line: usize,
    pub(crate) column: usize,
    /// Characters to select when the row opens.
    pub(crate) length: u32,
    pub(crate) severity: Severity,
    pub(crate) message: String,
    pub(crate) code: Option<String>,
    pub(crate) source: Arc<str>,
}

/// Sorts rows by file, then position, then severity.
pub(crate) fn sort_rows(rows: &mut [ProblemRow]) {
    rows.sort_by(|a, b| {
        (&a.path, a.line, a.column, a.severity).cmp(&(&b.path, b.line, b.column, b.severity))
    });
}

/// "2 errors, 1 warning" for the header; other severities count as notes.
pub(crate) fn summary(rows: &[ProblemRow]) -> String {
    let count = |severity| rows.iter().filter(|row| row.severity == severity).count();
    let errors = count(Severity::Error);
    let warnings = count(Severity::Warning);
    let notes = rows.len() - errors - warnings;
    let mut parts = Vec::new();
    for (count, one, many) in [
        (errors, "error", "errors"),
        (warnings, "warning", "warnings"),
        (notes, "note", "notes"),
    ] {
        if count > 0 {
            parts.push(format!("{count} {}", if count == 1 { one } else { many }));
        }
    }
    if parts.is_empty() {
        "No problems".to_owned()
    } else {
        parts.join(", ")
    }
}

/// Problems of every open editor that has a language tool.
pub(crate) fn collect(ws: &CresoWorkspace, cx: &gpui_kit::App) -> Vec<ProblemRow> {
    let mut rows = Vec::new();
    for (&doc_id, slot) in &ws.editors {
        let Some(tools) = slot.language.as_ref() else {
            continue;
        };
        let Some(path) = super::document_path(ws, doc_id) else {
            continue;
        };
        let file = path
            .file_name()
            .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
        let text = slot.state.read(cx).text();
        for item in tools.diagnostics.items() {
            let start = text.offset_to_position(item.range.start);
            let length = text
                .slice(item.range.start.min(text.len())..item.range.end.min(text.len()))
                .chars()
                .count();
            rows.push(ProblemRow {
                doc_id,
                path: path.clone(),
                file: file.clone(),
                line: usize::try_from(start.line).unwrap_or(0) + 1,
                column: usize::try_from(start.character).unwrap_or(0) + 1,
                length: u32::try_from(length).unwrap_or(0),
                severity: item.severity,
                message: item.message.clone(),
                code: item.code.clone(),
                source: Arc::clone(&tools.extension),
            });
        }
    }
    sort_rows(&mut rows);
    rows
}

/// [`ShowProblems`] handler.
pub(crate) fn on_show_problems(
    ws: &mut CresoWorkspace,
    _: &ShowProblems,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    open(ws, window, cx);
}

/// Opens the Problems list with the current problems.
pub(crate) fn open(
    ws: &mut CresoWorkspace,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let rows = collect(ws, cx);
    let active = ws.extensions.language_tools.is_active();
    let view = cx.new(|cx| ProblemsView::new(rows, active, cx));
    let subscription = cx.subscribe_in(
        &view,
        window,
        |ws, _, event: &ProblemsEvent, window, cx| match event {
            ProblemsEvent::Open(row) => {
                ws.dismiss_modal(window, cx);
                ws.open_file_at_location_selecting(
                    row.path.clone(),
                    row.line,
                    row.column,
                    row.length,
                    window,
                    cx,
                );
            }
        },
    );
    ws.present_modal(
        ActiveModal::Problems {
            view: view.clone(),
            _subscription: subscription,
        },
        None,
        window,
        cx,
    );
    let focus = view.read(cx).focus_handle.clone();
    focus.focus(window, cx);
}

/// Collects the rows again when the Problems list is open.
pub(crate) fn refresh(ws: &CresoWorkspace, cx: &mut Context<'_, CresoWorkspace>) {
    let Some(ActiveModal::Problems { view, .. }) = &ws.modal.active else {
        return;
    };
    let rows = collect(ws, cx);
    view.update(cx, |view, cx| view.set_rows(rows, cx));
}

/// Moves the selection of the open Problems list.
pub(crate) fn move_selection(
    ws: &CresoWorkspace,
    delta: isize,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    if let Some(ActiveModal::Problems { view, .. }) = &ws.modal.active {
        view.update(cx, |view, cx| view.move_selection(delta, cx));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(path: &str, line: usize, severity: Severity) -> ProblemRow {
        ProblemRow {
            doc_id: DocumentId::new(1),
            path: PathBuf::from(path),
            file: path.into(),
            line,
            column: 1,
            length: 1,
            severity,
            message: "m".into(),
            code: None,
            source: Arc::from("Lint"),
        }
    }

    #[test]
    fn rows_sort_by_file_and_position_and_summarize_by_severity() {
        let mut rows = vec![
            row("/b.rs", 1, Severity::Hint),
            row("/a.rs", 9, Severity::Warning),
            row("/a.rs", 2, Severity::Error),
        ];
        sort_rows(&mut rows);
        let order: Vec<_> = rows
            .iter()
            .map(|row| (row.file.as_str(), row.line))
            .collect();
        assert_eq!(order, [("/a.rs", 2), ("/a.rs", 9), ("/b.rs", 1)]);
        assert_eq!(summary(&rows), "1 error, 1 warning, 1 note");
        assert_eq!(summary(&[]), "No problems");
        rows.push(row("/c.rs", 1, Severity::Error));
        assert_eq!(summary(&rows), "2 errors, 1 warning, 1 note");
    }
}
