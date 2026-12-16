//! Quick Open query parsing (`:line`, `file:line`, `@symbol`, `#project-symbol`, `!marker`) and
//! helpers.

use std::path::Path;

use creso_core::{Document, DocumentId};
use creso_projects::{SymbolDef, extract_file_symbols};
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::input::Position;
use gpui_kit::{
    Context, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled,
    Window, div,
};

use crate::workspace::CresoWorkspace;
use crate::workspace::documents::PreviewCaret;

/// Parsed Quick Open (`Cmd+T`) input mode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum QuickOpenMode<'a> {
    /// `:42` or `:42:10` — jump to line/column in the active editor.
    GoToLine {
        line: Option<usize>,
        column: Option<usize>,
    },
    /// `@query` — filter symbols in the currently open file.
    FileSymbols(&'a str),
    /// `#query` — search symbols across the active project index.
    ProjectSymbols(&'a str),
    /// `!`, `!todo`, `!todo login` — TODO Explorer: markers in the project's comments.
    Markers(&'a str),
    /// Regular file/tab search, optionally suffixed with `:line` or `:line:col`.
    File {
        query: &'a str,
        line: Option<usize>,
        column: Option<usize>,
    },
}

/// Parses a non-command Quick Open query string into its specialized navigation mode.
pub(crate) fn parse_quick_open_mode(raw: &str) -> QuickOpenMode<'_> {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix(':') {
        let (line, column) = parse_line_col(rest);
        return QuickOpenMode::GoToLine { line, column };
    }
    if let Some(rest) = trimmed.strip_prefix('@') {
        return QuickOpenMode::FileSymbols(rest.trim());
    }
    if let Some(rest) = trimmed.strip_prefix('#') {
        return QuickOpenMode::ProjectSymbols(rest.trim());
    }
    if let Some(rest) = trimmed.strip_prefix('!') {
        return QuickOpenMode::Markers(rest.trim());
    }

    let (query, line, column) = split_file_and_line_suffix(trimmed);
    QuickOpenMode::File {
        query,
        line,
        column,
    }
}

fn parse_line_col(spec: &str) -> (Option<usize>, Option<usize>) {
    let spec = spec.trim();
    if spec.is_empty() {
        return (None, None);
    }
    let mut parts = spec.split(':');
    let line = parts
        .next()
        .and_then(|s| s.trim().parse::<usize>().ok())
        .filter(|&n| n > 0);
    let col = parts
        .next()
        .and_then(|s| s.trim().parse::<usize>().ok())
        .filter(|&n| n > 0);
    (line, col)
}

/// Splits trailing `:line` or `:line:col` off a file query (e.g. `Order.php:42:5`).
fn split_file_and_line_suffix(input: &str) -> (&str, Option<usize>, Option<usize>) {
    let Some((head, tail)) = input.rsplit_once(':') else {
        return (input, None, None);
    };
    let Ok(last_num) = tail.parse::<usize>() else {
        return (input, None, None);
    };
    if last_num == 0 || head.is_empty() {
        return (input, None, None);
    }
    if let Some((file_part, line_part)) = head.rsplit_once(':')
        && !file_part.is_empty()
        && let Ok(line_num) = line_part.parse::<usize>()
        && line_num > 0
    {
        return (file_part, Some(line_num), Some(last_num));
    }
    (head, Some(last_num), None)
}

/// Filters `symbols` by a case-insensitive query, preserving file order for empty queries.
pub(crate) fn filter_file_symbols(
    symbols: Vec<SymbolDef>,
    query: &str,
    limit: usize,
) -> Vec<SymbolDef> {
    let needle = query.trim().to_ascii_lowercase();
    if needle.is_empty() {
        return symbols.into_iter().take(limit).collect();
    }
    let mut scored: Vec<(i32, SymbolDef)> = symbols
        .into_iter()
        .filter_map(|sym| {
            let lower = sym.name.to_ascii_lowercase();
            let score = if lower == needle {
                500
            } else if lower.starts_with(&needle) {
                350
            } else if lower.contains(&needle) {
                200
            } else if sym
                .container
                .as_deref()
                .is_some_and(|c| c.to_ascii_lowercase().contains(&needle))
            {
                120
            } else {
                return None;
            };
            Some((score, sym))
        })
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.line.cmp(&b.1.line)));
    scored.into_iter().take(limit).map(|(_, sym)| sym).collect()
}

/// Filters open tabs in MRU order for Quick Open when no project tree is open, preserving any
/// parsed `:line[:col]` target coordinates from the query.
pub(crate) fn match_standalone_tabs<'a>(
    recent_docs: impl IntoIterator<Item = &'a Document>,
    file_query: &str,
    line: Option<usize>,
    column: Option<usize>,
    limit: usize,
) -> Vec<(&'a Document, Option<usize>, Option<usize>)> {
    let needle = file_query.to_ascii_lowercase();
    recent_docs
        .into_iter()
        .filter(|doc| {
            needle.is_empty()
                || doc.display_name().to_ascii_lowercase().contains(&needle)
                || doc
                    .path()
                    .and_then(Path::to_str)
                    .is_some_and(|p| p.to_ascii_lowercase().contains(&needle))
        })
        .take(limit)
        .map(|doc| (doc, line, column))
        .collect()
}

/// Formats a Quick Open row's language badge with an optional `:line` or `:line:col` prefix.
pub(crate) fn format_quick_open_location_label(
    language_name: &str,
    line: Option<usize>,
    column: Option<usize>,
) -> String {
    match (line, column) {
        (Some(l), Some(c)) => format!(":{l}:{c} · {language_name}"),
        (Some(l), None) => format!(":{l} · {language_name}"),
        (None, _) => language_name.to_owned(),
    }
}

impl CresoWorkspace {
    /// Extracts live symbols from the currently focused text editor buffer.
    pub(crate) fn active_document_symbols(&self, limit_query: Option<&str>) -> Vec<SymbolDef> {
        if !self.config.symbol_navigation {
            return Vec::new();
        }
        let Some(doc_id) = self.active_focused_doc_id() else {
            return Vec::new();
        };
        let Some(doc) = self.tabs.document(doc_id) else {
            return Vec::new();
        };
        let path = doc.path().unwrap_or_else(|| Path::new("<buffer>"));
        let rel = doc.display_name();
        let symbols = extract_file_symbols(path, &rel, doc.language(), &doc.text());
        match limit_query {
            Some(q) => filter_file_symbols(symbols, q, crate::modals::QUICK_OPEN_LIMIT),
            None => symbols,
        }
    }

    /// Activates an open tab selected from Quick Open and moves its caret to the optional 1-based
    /// `line` and `column`.
    pub(crate) fn activate_quick_open_tab(
        &mut self,
        doc_id: DocumentId,
        line: Option<usize>,
        column: Option<usize>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.dismiss_modal(window, cx);
        crate::workspace::navigation::record_jump_origin(self, cx);
        self.activate_open_tab(doc_id, window, cx);
        if let Some(target_line) = line {
            let target_line = u32::try_from(target_line.saturating_sub(1)).unwrap_or(0);
            let target_col = u32::try_from(column.unwrap_or(1).saturating_sub(1)).unwrap_or(0);
            let caret = PreviewCaret::from(Position::new(target_line, target_col));
            self.apply_preview_cursor(doc_id, Some(caret), true, window, cx);
            cx.notify();
        }
    }

    /// Moves the active editor caret to the 1-based `line` and `column`. A jump: Go Back
    /// returns to where the caret was before.
    pub(crate) fn jump_to_line_in_active_editor(
        &mut self,
        line: usize,
        column: usize,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(doc_id) = self.active_focused_doc_id() else {
            return;
        };
        let target_line = u32::try_from(line.saturating_sub(1)).unwrap_or(0);
        let target_col = u32::try_from(column.saturating_sub(1)).unwrap_or(0);
        let caret = PreviewCaret::from(Position::new(target_line, target_col));
        crate::workspace::navigation::record_jump_origin(self, cx);
        self.apply_preview_cursor(doc_id, Some(caret), true, window, cx);
        cx.notify();
    }

    /// Renders a Go-to-Line row inside the Quick Open modal.
    pub(crate) fn render_quick_open_go_to_line_row(
        index: usize,
        line: usize,
        column: usize,
        max_lines: usize,
        is_selected: bool,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let selected_surface = theme.sidebar_accent;
        let clamped_line = line.clamp(1, max_lines.max(1));
        let subtitle = if column > 1 {
            format!("Line {clamped_line}, col {column} of {max_lines}")
        } else {
            format!("Line {clamped_line} of {max_lines}")
        };

        div()
            .id(("quick-open-line-row", index))
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .px_3()
            .py_1p5()
            .rounded_md()
            .cursor_pointer()
            .bg(if is_selected {
                selected_surface
            } else {
                theme.popover
            })
            .text_color(if is_selected {
                theme.sidebar_accent_foreground
            } else {
                theme.popover_foreground
            })
            .hover(move |row| row.bg(selected_surface))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.dismiss_modal(window, cx);
                this.jump_to_line_in_active_editor(clamped_line, column, window, cx);
            }))
            .child(div().text_sm().child(format!("Go to line {clamped_line}")))
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(subtitle),
            )
    }

    /// Renders a symbol row (`@symbol` or `#symbol`) inside the Quick Open modal.
    pub(crate) fn render_quick_open_symbol_row(
        index: usize,
        symbol: &SymbolDef,
        in_current_file: bool,
        is_selected: bool,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let selected_surface = theme.sidebar_accent;
        let accent = theme.primary;
        let muted = theme.muted_foreground;
        let path = symbol.path.clone();
        let line = symbol.line;
        let col = symbol.column;
        let label = symbol.container.as_ref().map_or_else(
            || symbol.name.clone(),
            |container| format!("{container}::{}", symbol.name),
        );
        let location = if in_current_file {
            format!(":{line}")
        } else {
            format!("{}:{line}", symbol.relative_path)
        };

        div()
            .id(("quick-open-symbol-row", index))
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap_2()
            .px_3()
            .py_1p5()
            .rounded_md()
            .cursor_pointer()
            .bg(if is_selected {
                selected_surface
            } else {
                theme.popover
            })
            .text_color(if is_selected {
                theme.sidebar_accent_foreground
            } else {
                theme.popover_foreground
            })
            .hover(move |row| row.bg(selected_surface))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.dismiss_modal(window, cx);
                if in_current_file {
                    this.jump_to_line_in_active_editor(line, col, window, cx);
                } else {
                    this.open_file_at_location(path.clone(), line, col, window, cx);
                }
            }))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .min_w_0()
                    .child(
                        div()
                            .px_1()
                            .rounded_sm()
                            .bg(accent.opacity(0.15))
                            .text_xs()
                            .text_color(accent)
                            .child(symbol.kind.badge()),
                    )
                    .child(div().text_sm().truncate().child(label)),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .text_xs()
                    .text_color(muted)
                    .child(location),
            )
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use creso_core::{Document, DocumentId};

    use super::{
        QuickOpenMode, format_quick_open_location_label, match_standalone_tabs,
        parse_quick_open_mode,
    };

    #[test]
    fn parses_line_symbol_and_file_line_queries() {
        assert_eq!(
            parse_quick_open_mode(":42"),
            QuickOpenMode::GoToLine {
                line: Some(42),
                column: None,
            }
        );
        assert_eq!(
            parse_quick_open_mode(":42:10"),
            QuickOpenMode::GoToLine {
                line: Some(42),
                column: Some(10),
            }
        );
        assert_eq!(
            parse_quick_open_mode("@createOrder"),
            QuickOpenMode::FileSymbols("createOrder")
        );
        assert_eq!(
            parse_quick_open_mode("#OrderService"),
            QuickOpenMode::ProjectSymbols("OrderService")
        );
        assert_eq!(
            parse_quick_open_mode("!todo login"),
            QuickOpenMode::Markers("todo login")
        );
        assert_eq!(parse_quick_open_mode(" ! "), QuickOpenMode::Markers(""));
        assert_eq!(
            parse_quick_open_mode("OrderController.php:128"),
            QuickOpenMode::File {
                query: "OrderController.php",
                line: Some(128),
                column: None,
            }
        );
        assert_eq!(
            parse_quick_open_mode("OrderController.php:128:9"),
            QuickOpenMode::File {
                query: "OrderController.php",
                line: Some(128),
                column: Some(9),
            }
        );
        assert_eq!(
            parse_quick_open_mode("OrderController.php"),
            QuickOpenMode::File {
                query: "OrderController.php",
                line: None,
                column: None,
            }
        );
    }

    #[test]
    fn standalone_tab_matches_preserve_line_and_column_coordinates() -> Result<(), &'static str> {
        let foo = Document::new_at_path(DocumentId::new(1), PathBuf::from("/tmp/foo.rs"));
        let bar = Document::new_at_path(DocumentId::new(2), PathBuf::from("/tmp/bar.rs"));
        let docs = [&foo, &bar];

        let QuickOpenMode::File {
            query,
            line,
            column,
        } = parse_quick_open_mode("foo.rs:42:7")
        else {
            return Err("expected file mode");
        };
        let matches = match_standalone_tabs(docs, query, line, column, 14);
        assert_eq!(matches.len(), 1);
        assert_eq!(
            matches.first().map(|(doc, l, c)| (doc.id(), *l, *c)),
            Some((DocumentId::new(1), Some(42), Some(7)))
        );
        assert_eq!(
            format_quick_open_location_label("Rust", Some(42), None),
            ":42 · Rust"
        );
        assert_eq!(
            format_quick_open_location_label("Rust", Some(42), Some(7)),
            ":42:7 · Rust"
        );
        assert_eq!(format_quick_open_location_label("Rust", None, None), "Rust");
        Ok(())
    }
}
