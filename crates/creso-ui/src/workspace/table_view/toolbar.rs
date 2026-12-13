//! The table tab's toolbar (text mode, delimiter, header row, row and column tools, sorting,
//! filtering, and the size of the table) and the notice line under it.

use creso_core::table::{Delimiter, SortOrder};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{Selectable as _, Sizable as _};
use gpui_kit::{AnyElement, Context, IntoElement, ParentElement as _, Styled as _, Window, div};

use super::{Phase, TableView, TableViewEvent};

impl TableView {
    pub(super) fn render_toolbar(&self, cx: &Context<'_, Self>) -> AnyElement {
        let theme = cx.theme();
        let id = self.doc_id.raw();
        let header = self.header();
        div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap_1()
            .px_2()
            .py_1()
            .border_b_1()
            .border_color(theme.border)
            .child(text_button(self, cx))
            .child(self.delimiter_menu(cx))
            .child(
                Button::new(("table-header", id))
                    .xsmall()
                    .ghost()
                    .selected(header)
                    .label("Header Row")
                    .tooltip("Show the first row as column names")
                    .on_click(
                        cx.listener(move |this, _, _, cx| this.set_header(Some(!header), cx)),
                    ),
            )
            .children(TOOLS.iter().map(|&(name, label, tooltip, action)| {
                tool((name, id), label, tooltip, cx, action)
            }))
            .child(div().flex_1())
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(self.status_text()),
            )
            .into_any_element()
    }

    /// The Delimiter dropdown: detect automatically or pick one.
    fn delimiter_menu(&self, cx: &Context<'_, Self>) -> impl IntoElement + use<> {
        let delimiter = self.delimiter_choice.or(self.delimiter).unwrap_or_default();
        let label = if self.delimiter_choice.is_some() {
            format!("Delimiter: {} ▾", delimiter.label())
        } else {
            format!("Delimiter: {} (auto) ▾", delimiter.label())
        };
        let entity = cx.entity().downgrade();
        let choice = self.delimiter_choice;
        Button::new(("table-delimiter", self.doc_id.raw()))
            .xsmall()
            .ghost()
            .label(label)
            .dropdown_menu(move |mut menu, _, _| {
                let options = std::iter::once((None, "Detect Automatically"))
                    .chain(Delimiter::ALL.map(|delimiter| (Some(delimiter), delimiter.label())));
                for (option, label) in options {
                    let entity = entity.clone();
                    menu = menu.item(
                        PopupMenuItem::new(label)
                            .checked(choice == option)
                            .on_click(move |_, _, cx| {
                                let _ =
                                    entity.update(cx, |view, cx| view.set_delimiter(option, cx));
                            }),
                    );
                }
                menu
            })
    }

    /// Rows and columns, and how many rows the filter shows.
    fn status_text(&self) -> String {
        if self.phase != Phase::Ready {
            return String::new();
        }
        let data_rows = self.table.row_count() - self.first_row();
        let mut text = format!(
            "{} rows × {} columns",
            group_digits(data_rows),
            self.table.column_count()
        );
        if self.rows.is_filtered() {
            text = format!("{} of {text}", group_digits(self.rows.len()));
        }
        if self.stale {
            text.push_str(" · updating…");
        }
        text
    }

    pub(super) fn render_notice(&self, cx: &Context<'_, Self>) -> Option<AnyElement> {
        let notice = self.notice.clone()?;
        let theme = cx.theme();
        Some(
            div()
                .flex()
                .flex_shrink_0()
                .items_center()
                .gap_2()
                .px_2()
                .py_1()
                .text_xs()
                .text_color(theme.muted_foreground)
                .bg(theme.secondary)
                .border_b_1()
                .border_color(theme.border)
                .child(div().flex_1().child(notice))
                .child(
                    Button::new(("table-notice-close", self.doc_id.raw()))
                        .xsmall()
                        .ghost()
                        .label("Dismiss")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.notice = None;
                            cx.notify();
                        })),
                )
                .into_any_element(),
        )
    }
}

/// What a toolbar button runs.
type ToolAction = fn(&mut TableView, &mut Window, &mut Context<'_, TableView>);

/// The row, column, sort, and filter buttons: element ID, label, tooltip, and action.
const TOOLS: [(&str, &str, &str, ToolAction); 7] = [
    (
        "table-add-row",
        "+ Row",
        "Insert a row below",
        |this, window, cx| {
            this.insert_row(window, cx);
        },
    ),
    (
        "table-del-row",
        "− Row",
        "Delete the selected rows",
        |this, window, cx| {
            this.delete_selected_rows(window, cx);
        },
    ),
    (
        "table-add-col",
        "+ Column",
        "Insert a column to the right",
        |this, window, cx| {
            this.insert_column_right(window, cx);
        },
    ),
    (
        "table-del-col",
        "− Column",
        "Delete the selected columns",
        |this, window, cx| {
            this.delete_selected_columns(window, cx);
        },
    ),
    (
        "table-sort-up",
        "Sort A→Z",
        "Sort the rows by the active column",
        |this, window, cx| {
            this.sort(SortOrder::Ascending, window, cx);
        },
    ),
    (
        "table-sort-down",
        "Sort Z→A",
        "Sort the rows by the active column, descending",
        |this, window, cx| this.sort(SortOrder::Descending, window, cx),
    ),
    (
        "table-filter",
        "Filter…",
        "Show only rows that contain some text",
        |this, window, cx| {
            this.open_filter(window, cx);
        },
    ),
];

/// A small toolbar button that runs `action` on the view.
fn tool(
    id: (&'static str, u64),
    label: &'static str,
    tooltip: &'static str,
    cx: &Context<'_, TableView>,
    action: ToolAction,
) -> Button {
    Button::new(id)
        .xsmall()
        .ghost()
        .label(label)
        .tooltip(tooltip)
        .on_click(cx.listener(move |this, _, window, cx| action(this, window, cx)))
}

/// Edit as Text: shows the tab's text editor.
pub(super) fn text_button(view: &TableView, cx: &Context<'_, TableView>) -> Button {
    Button::new(("table-show-text", view.doc_id.raw()))
        .xsmall()
        .ghost()
        .label("Edit as Text")
        .tooltip("Show this file in the text editor")
        .on_click(cx.listener(|_, _, _, cx| cx.emit(TableViewEvent::ShowText)))
}

/// `1234567` as `1,234,567`.
fn group_digits(value: usize) -> String {
    let digits = value.to_string();
    let mut grouped = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    grouped
}

#[cfg(test)]
mod tests {
    #[test]
    fn groups_digits_in_threes() {
        assert_eq!(super::group_digits(0), "0");
        assert_eq!(super::group_digits(999), "999");
        assert_eq!(super::group_digits(1000), "1,000");
        assert_eq!(super::group_digits(1_234_567), "1,234,567");
    }
}
