//! Everything around the grid of a workbook tab: the toolbar, what the workbook keeps but
//! does not show, the formula bar, the filter bar, notices, and the sheet tabs.

use creso_workbook::cellref::cell_name;
use creso_workbook::{LookToggle, SaveTarget, Session};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{Disableable as _, Selectable as _, Sizable as _};
use gpui_kit::{
    AnyElement, AppContext as _, Context, Div, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, StatefulInteractiveElement as _, Styled as _,
    Subscription, Window, div, px,
};

use super::commands::RowMove;
use super::{Phase, WorkbookView, WorkbookViewEvent};

/// The open filter bar.
pub(super) struct FilterBar {
    input: Entity<InputState>,
    _subscription: Subscription,
}

impl Render for WorkbookView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        render_span!("WorkbookView");
        self.open_if_needed(cx);
        let family = cx.theme().mono_font_family.clone();
        if self
            .char_width
            .as_ref()
            .is_none_or(|(measured, _)| *measured != family)
            && let Some(width) = crate::workspace::mono_width::measure_char_width(window, &family)
        {
            self.char_width = Some((family.clone(), width));
        }
        let focused = self.focus.is_focused(window);
        div()
            .id(("workbook-view", self.doc_id.raw()))
            // ⌘F is also bound globally to Find in File, which wins over the view's own binding.
            // On the root, it also covers ⌘F typed in the view's find or filter field.
            .on_action(cx.listener(|this, _: &gpui_kit::component::input::Search, window, cx| {
                this.open_filter(window, cx);
            }))
            .flex()
            .flex_col()
            .size_full()
            .min_h(px(0.0))
            .bg(cx.theme().background)
            .child(self.render_toolbar(cx))
            .children(self.render_info(cx))
            .children(self.render_formula_bar(cx))
            .children(self.render_filter_bar(cx))
            .children(self.render_notice(cx))
            .child(self.render_body(family, focused, cx))
            .children(self.render_sheet_tabs(cx))
    }
}

/// What a toolbar button runs.
type ToolAction = fn(&mut WorkbookView, &mut Window, &mut Context<'_, WorkbookView>);

/// Row, sort, and filter buttons: element ID, label, tooltip, whether it changes the file, and
/// the action.
const TOOLS: [(&str, &str, &str, bool, ToolAction); 5] = [
    (
        "workbook-sort-up",
        "Sort A→Z",
        "Sort the rows below the first by the active column (or only the selected rows)",
        true,
        |this, _, cx| this.move_rows(RowMove::Sort { descending: false }, cx),
    ),
    (
        "workbook-sort-down",
        "Sort Z→A",
        "Sort the rows below the first by the active column, descending",
        true,
        |this, _, cx| this.move_rows(RowMove::Sort { descending: true }, cx),
    ),
    (
        "workbook-insert-row",
        "Insert Row",
        "Insert an empty row above the active row",
        true,
        |this, _, cx| this.move_rows(RowMove::InsertAbove, cx),
    ),
    (
        "workbook-add-row",
        "+ Row",
        "Add an empty row below the last row",
        true,
        |this, _, cx| this.add_row(cx),
    ),
    (
        "workbook-filter",
        "Filter…",
        "Show only rows that contain some text",
        false,
        |this, window, cx| this.open_filter(window, cx),
    ),
];

/// The formatting buttons: element ID, label, tooltip, and what they toggle.
const LOOKS: [(&str, &str, &str, LookToggle); 3] = [
    ("workbook-bold", "B", "Bold", LookToggle::Bold),
    ("workbook-italic", "I", "Italic", LookToggle::Italic),
    (
        "workbook-underline",
        "U",
        "Underline",
        LookToggle::Underline,
    ),
];

impl WorkbookView {
    /// Why nothing in the active sheet can change, if nothing can.
    fn read_only(&self) -> Option<&str> {
        let session = self.session.as_ref()?;
        session
            .read_only_reason()
            .or_else(|| session.sheet(self.active)?.read_only_reason())
    }

    fn render_toolbar(&self, cx: &Context<'_, Self>) -> AnyElement {
        let theme = cx.theme();
        let id = self.doc_id.raw();
        let locked = self.read_only().is_some() || self.grid().is_none();
        let looks = LOOKS.iter().map(|&(name, label, tooltip, toggle)| {
            Button::new((name, id))
                .xsmall()
                .ghost()
                .label(label)
                .tooltip(tooltip)
                .disabled(locked)
                .selected(self.active_look(toggle))
                .on_click(cx.listener(move |this, _, _, cx| this.toggle_look(toggle, cx)))
        });
        let tools = TOOLS.iter().map(|&(name, label, tooltip, writes, action)| {
            Button::new((name, id))
                .xsmall()
                .ghost()
                .label(label)
                .tooltip(tooltip)
                .disabled((writes && locked) || self.grid().is_none())
                .on_click(cx.listener(move |this, _, window, cx| action(this, window, cx)))
        });
        div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap_1()
            .px_2()
            .py_1()
            .border_b_1()
            .border_color(theme.border)
            .children(looks)
            .child(div().w(px(8.0)))
            .children(tools)
            .child(div().flex_1())
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(self.status_text()),
            )
            .into_any_element()
    }

    /// Size of the sheet, the filter, and whether a save runs.
    fn status_text(&self) -> String {
        let mut parts = Vec::new();
        if let (Some(sheet), Some(grid)) = (self.sheet(), self.grid()) {
            let mut size = format!(
                "{} rows × {} columns",
                sheet.row_count(),
                sheet.column_count()
            );
            if grid.rows.is_filtered() {
                size = format!("{} of {size}", grid.rows.len());
            }
            parts.push(size);
        }
        if self.read_only().is_some() {
            parts.push("Read-only".to_owned());
        }
        if self.saving.is_some() {
            parts.push("Saving…".to_owned());
        }
        if self.row_move.is_some() {
            parts.push("Checking formulas…".to_owned());
        }
        parts.join(" · ")
    }

    /// Lines under the toolbar: why the workbook is read-only, what it keeps without showing,
    /// and whether formula results may be out of date.
    fn render_info(&self, cx: &Context<'_, Self>) -> Option<AnyElement> {
        let session = self.session.as_ref()?;
        let theme = cx.theme();
        let mut lines: Vec<String> = Vec::new();
        if let Some(reason) = self.read_only() {
            lines.push(format!("Read-only: {reason}"));
        }
        let kept = session.book().kept_unshown(self.sheet());
        if !kept.is_empty() {
            lines.push(format!(
                "Kept unchanged but not shown here: {}.",
                kept.join(", ")
            ));
        }
        if session.results_may_be_stale() {
            lines.push(stale_text(session).to_owned());
        }
        if lines.is_empty() {
            return None;
        }
        Some(
            div()
                .flex()
                .flex_col()
                .flex_shrink_0()
                .px_2()
                .py_1()
                .gap_0p5()
                .text_xs()
                .text_color(theme.muted_foreground)
                .bg(theme.secondary)
                .border_b_1()
                .border_color(theme.border)
                .children(lines.into_iter().map(|line| div().child(line)))
                .into_any_element(),
        )
    }

    /// The address and the content of the active cell (a formula as typed).
    fn render_formula_bar(&self, cx: &Context<'_, Self>) -> Option<AnyElement> {
        let session = self.session.as_ref()?;
        let grid = self.grid()?;
        let (index, column) = grid.selection.active;
        let row = u32::try_from(grid.rows.record(index)?).ok()?;
        let column = u32::try_from(column).ok()?;
        let info = session.info(self.active, row, column);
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
                .child(
                    div()
                        .w(px(64.0))
                        .text_color(theme.muted_foreground)
                        .child(cell_name(row, column)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .font_family(theme.mono_font_family.clone())
                        .child(info.input),
                )
                .children(
                    info.note
                        .map(|note| div().text_color(theme.muted_foreground).child(note)),
                )
                .into_any_element(),
        )
    }

    /// Whether the keyboard focus is in this tab: on the grid, in a cell, or in the filter
    /// field. The field sits above the grid, outside its focus handle.
    pub(crate) fn holds_focus(&self, window: &Window, cx: &gpui_kit::App) -> bool {
        self.focus.contains_focused(window, cx)
            || self.cell_editor_focused(window, cx)
            || self.filter_bar.as_ref().is_some_and(|bar| {
                gpui_kit::Focusable::focus_handle(bar.input.read(cx), cx).is_focused(window)
            })
    }

    /// Opens (or focuses) the filter bar of the active sheet.
    pub(super) fn open_filter(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if self.editing.is_some() || self.grid().is_none() {
            return;
        }
        let bar = self.filter_bar.take().unwrap_or_else(|| {
            let input =
                cx.new(|cx| InputState::new(window, cx).placeholder("Show rows that contain…"));
            let subscription =
                cx.subscribe_in(&input, window, |this, input, event: &InputEvent, _, cx| {
                    if matches!(event, InputEvent::Change) {
                        let query = input.read(cx).value().to_string();
                        this.set_filter(query, cx);
                    }
                });
            FilterBar {
                input,
                _subscription: subscription,
            }
        });
        bar.input.update(cx, |input, cx| input.focus(window, cx));
        self.filter_bar = Some(bar);
        cx.notify();
    }

    /// Closes the filter bar and shows every row of the active sheet again.
    pub(super) fn clear_filter(&mut self, cx: &mut Context<'_, Self>) {
        self.filter_bar = None;
        if self.grid().is_some_and(|grid| !grid.filter.is_empty()) {
            self.set_filter(String::new(), cx);
        }
        cx.notify();
    }

    fn render_filter_bar(&self, cx: &Context<'_, Self>) -> Option<AnyElement> {
        let bar = self.filter_bar.as_ref()?;
        let grid = self.grid()?;
        let theme = cx.theme();
        let id = self.doc_id.raw();
        let label = if grid.filter.is_empty() {
            String::new()
        } else if grid.filter_task.is_some() {
            "Filtering…".to_owned()
        } else {
            format!("{} rows shown", grid.rows.len())
        };
        Some(
            div()
                .id(("workbook-filter-bar", id))
                .key_context("FileFind")
                .flex()
                .flex_shrink_0()
                .items_center()
                .gap_2()
                .p_1()
                .bg(theme.secondary)
                .on_action(
                    cx.listener(|this, _: &crate::actions::CloseFileFind, window, cx| {
                        this.clear_filter(cx);
                        this.focus.focus(window, cx);
                    }),
                )
                // Escape in the field arrives as the global `DismissModal`.
                .on_action(
                    cx.listener(|this, _: &crate::actions::DismissModal, window, cx| {
                        this.clear_filter(cx);
                        this.focus.focus(window, cx);
                    }),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child("Filter"),
                )
                .child(div().w(px(320.0)).child(Input::new(&bar.input).small()))
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(label),
                )
                .child(div().flex_1())
                .child(
                    Button::new(("workbook-filter-close", id))
                        .xsmall()
                        .ghost()
                        .label("Clear Filter")
                        .tooltip("Show every row again (hidden rows are never removed)")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.clear_filter(cx);
                            this.focus.focus(window, cx);
                        })),
                )
                .into_any_element(),
        )
    }

    /// Why the last action did nothing, with Replace File and Save As after a conflict.
    fn render_notice(&self, cx: &Context<'_, Self>) -> Option<AnyElement> {
        let notice = self.notice.clone()?;
        let theme = cx.theme();
        let id = self.doc_id.raw();
        let conflict = self.conflict.then(|| {
            div()
                .flex()
                .gap_1()
                .child(
                    Button::new(("workbook-replace", id))
                        .xsmall()
                        .ghost()
                        .label("Replace File")
                        .tooltip("Save your version over the changed file")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.save(SaveTarget::InPlace { overwrite: true }, false, cx);
                        })),
                )
                .child(
                    Button::new(("workbook-save-copy", id))
                        .xsmall()
                        .ghost()
                        .label("Save As…")
                        .on_click(
                            cx.listener(|_, _, _, cx| cx.emit(WorkbookViewEvent::RequestSaveAs)),
                        ),
                )
        });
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
                .children(conflict)
                .child(
                    Button::new(("workbook-notice-close", id))
                        .xsmall()
                        .ghost()
                        .label("Dismiss")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.notice = None;
                            this.conflict = false;
                            cx.notify();
                        })),
                )
                .into_any_element(),
        )
    }

    /// The grid, or what is happening instead.
    fn render_body(
        &self,
        family: SharedString,
        focused: bool,
        cx: &Context<'_, Self>,
    ) -> AnyElement {
        let message: SharedString = match &self.phase {
            Phase::Idle | Phase::Opening => "Opening the workbook…".into(),
            Phase::Failed(message) => {
                format!("This workbook could not be opened: {message}").into()
            }
            Phase::Ready => {
                if let Some(grid) = self.grid() {
                    return self.render_grid(grid, family, focused, cx);
                }
                self.failed
                    .iter()
                    .find(|(index, _)| *index == self.active)
                    .map_or_else(
                        || "Reading the sheet…".into(),
                        |(_, message)| format!("This sheet could not be read: {message}").into(),
                    )
            }
        };
        div()
            .id(("workbook-body", self.doc_id.raw()))
            .track_focus(&self.focus)
            .flex()
            .flex_1()
            .items_center()
            .justify_center()
            .min_h(px(0.0))
            .text_sm()
            .text_color(cx.theme().muted_foreground)
            .child(message)
            .into_any_element()
    }

    /// One tab per sheet; hidden sheets are marked.
    fn render_sheet_tabs(&self, cx: &Context<'_, Self>) -> Option<AnyElement> {
        let session = self.session.as_ref()?;
        let theme = cx.theme();
        let id = self.doc_id.raw();
        let tabs = session
            .book()
            .sheets()
            .iter()
            .enumerate()
            .map(|(index, sheet)| {
                let label = if sheet.hidden {
                    format!("{} (hidden)", sheet.name)
                } else {
                    sheet.name.clone()
                };
                Button::new((
                    "workbook-sheet",
                    id.wrapping_mul(10_000).wrapping_add(index as u64),
                ))
                .xsmall()
                .ghost()
                .label(label)
                .selected(index == self.active)
                .on_click(
                    cx.listener(move |this, _, window, cx| this.show_sheet(index, window, cx)),
                )
            });
        Some(
            sheet_bar(div(), theme.border)
                .id(("workbook-sheets", id))
                .overflow_x_scroll()
                .children(tabs)
                .into_any_element(),
        )
    }
}

/// The bar the sheet tabs sit in.
fn sheet_bar(base: Div, border: gpui_kit::Hsla) -> Div {
    base.flex()
        .flex_shrink_0()
        .items_center()
        .gap_1()
        .px_2()
        .py_0p5()
        .border_t_1()
        .border_color(border)
}

/// What the stale-results line says: unsaved value edits, or a file (as opened or as saved
/// here) whose cached results Excel recalculates when it opens it.
fn stale_text(session: &Session) -> &'static str {
    if session.has_unsaved_value_edits() {
        "Values changed: formula results may be out of date until Excel recalculates them when it opens the file."
    } else {
        "Formula results show the values last saved by Excel and are recalculated when Excel opens the file. CresoEdit never recalculates."
    }
}
