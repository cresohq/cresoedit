//! The custom editor tab's element tree: toolbar, header row, the visible rows, scrollbar and
//! status line. Only the rows on screen are built.

use std::cell::Cell as StdCell;
use std::rc::Rc;

use creso_extensions::editors::{Align, Cell, CellText, Column, Input, Tone};
use creso_kit::base::ElementExt as _;
use creso_kit::component::ActiveTheme as _;
use creso_kit::component::Disableable as _;
use creso_kit::component::Sizable as _;
use creso_kit::component::button::{Button, ButtonVariants as _};
use creso_kit::{
    AnyElement, App, Bounds, Context, FontWeight, Hsla, InteractiveElement as _, IntoElement,
    MouseButton, ParentElement as _, Pixels, Render, SharedString, Styled as _, Window, div, px,
};

use super::geometry::{self, FONT_SIZE, PADDING_X, ROW_HEIGHT};
use super::model::selected;
use super::view::{CustomEditorView, Phase};

impl Render for CustomEditorView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        render_span!("CustomEditorView");
        if self.phase == Phase::Idle {
            self.start_open(cx);
        }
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
        let body = self.render_body(&family, focused, window, cx);
        div()
            .id(("custom-editor", self.doc_id.raw()))
            // ⌘F is also bound to Find in File, which wins over a binding of the grid. On the
            // root it also covers ⌘F typed in the prompt field.
            .on_action(
                cx.listener(|this, _: &creso_kit::component::input::Search, window, cx| {
                    this.on_find(window, cx);
                }),
            )
            .flex()
            .flex_col()
            .size_full()
            .min_h(px(0.0))
            .bg(cx.theme().background)
            .children(self.render_toolbar(cx))
            .children(self.render_prompt(window, cx))
            .child(body)
            .children(self.render_status(cx))
    }
}

/// The color of `tone` in the current theme.
pub(super) fn tone_color(tone: Tone, cx: &App) -> Hsla {
    let theme = cx.theme();
    match tone {
        Tone::Muted => theme.muted_foreground,
        Tone::Accent => theme.primary,
        Tone::Danger => theme.danger,
        Tone::Warning => theme.warning,
        Tone::Success => theme.success,
        Tone::Highlight => theme.warning.opacity(0.35),
        // Tones of newer SDK versions.
        _ => theme.foreground,
    }
}

fn message(text: impl Into<SharedString>, cx: &App) -> AnyElement {
    div()
        .p_4()
        .text_sm()
        .text_color(cx.theme().muted_foreground)
        .child(text.into())
        .into_any_element()
}

impl CustomEditorView {
    fn render_toolbar(&self, cx: &Context<'_, Self>) -> Option<AnyElement> {
        if self.text.is_none() && (self.layout.toolbar.is_empty() || self.phase != Phase::Open) {
            return None;
        }
        let theme = cx.theme();
        let buttons = self.layout.toolbar.iter().enumerate().map(|(index, tool)| {
            let id = tool.id.clone();
            let opens_prompt = tool.prompt.is_some();
            let mut button = Button::new(("custom-editor-tool", index))
                .label(tool.label.clone())
                .xsmall()
                .disabled(tool.disabled)
                .on_click(cx.listener(move |this, _, window, cx| {
                    if opens_prompt {
                        this.open_prompt(&id, window, cx);
                    } else {
                        this.send(Input::command(id.clone()), cx);
                    }
                }));
            button = if tool.toggled {
                button.primary()
            } else {
                button.ghost()
            };
            if let Some(tooltip) = tool.tooltip.clone() {
                button = button.tooltip(tooltip);
            }
            button.into_any_element()
        });
        Some(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_1()
                .px_2()
                .py_1()
                .border_b_1()
                .border_color(theme.border)
                .children(self.text.as_ref().map(|_| {
                    Button::new("custom-edit-text")
                        .xsmall()
                        .ghost()
                        .label(tr!("extensions.custom_editor.edit_as_text"))
                        .on_click(cx.listener(|this, _, _, cx| this.show_text(cx)))
                }))
                .children(buttons.filter(|_| self.phase == Phase::Open))
                .into_any_element(),
        )
    }

    fn render_status(&self, cx: &Context<'_, Self>) -> Option<AnyElement> {
        if self.phase != Phase::Open {
            return None;
        }
        let text = self.layout.status.clone();
        let controls = self.render_canvas_controls(cx);
        if text.is_none() && controls.is_none() {
            return None;
        }
        let theme = cx.theme();
        Some(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .flex_shrink_0()
                .px_3()
                .py_0p5()
                .border_t_1()
                .border_color(theme.border)
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(div().overflow_hidden().whitespace_nowrap().children(text))
                .children(controls)
                .into_any_element(),
        )
    }

    fn render_failure(&self, text: SharedString, cx: &Context<'_, Self>) -> AnyElement {
        let info = if !self.available {
            tr!("extensions.custom_editor.enable_a_compatible_version_of_this")
        } else if self.dirty && self.recovery.is_none() {
            tr!("extensions.custom_editor.recovery_was_unavailable_for_this_tab")
        } else if self.dirty {
            tr!("extensions.custom_editor.restore_confirmed_edits_in_this_tab")
        } else {
            ""
        };
        let retry = self.available && (!self.dirty || self.recovery.is_some());
        div()
            .flex()
            .flex_col()
            .items_start()
            .child(message(text, cx))
            .children((!info.is_empty()).then(|| message(info, cx)))
            .children(retry.then(|| {
                div().px_4().child(
                    Button::new("restart-custom-editor")
                        .small()
                        .primary()
                        .label(if self.dirty {
                            tr!("extensions.custom_editor.restore_edits")
                        } else {
                            tr!("extensions.custom_editor.restart_editor")
                        })
                        .on_click(cx.listener(|view, _, window, cx| {
                            if matches!(view.phase, Phase::Failed(_)) {
                                view.focus.focus(window, cx);
                                view.start_open(cx);
                                cx.notify();
                            }
                        })),
                )
            }))
            .into_any_element()
    }

    fn render_body(
        &mut self,
        family: &SharedString,
        focused: bool,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) -> AnyElement {
        let base = div()
            .id(("custom-editor-grid", self.doc_id.raw()))
            .key_context(super::actions::CUSTOM_EDITOR_CONTEXT)
            .track_focus(&self.focus)
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.0))
            .overflow_hidden();
        match &self.phase {
            Phase::Open => {}
            Phase::Failed(text) => {
                return base
                    .child(self.render_failure(text.clone(), cx))
                    .into_any_element();
            }
            Phase::Idle | Phase::Opening => {
                return base
                    .child(message(tr!("extensions.custom_editor.opening"), cx))
                    .into_any_element();
            }
        }
        if self.canvas.is_some() {
            return self.render_canvas(base, window, cx);
        }
        self.fetch_visible(cx);
        let Some((_, char_width)) = self.char_width.clone() else {
            return base.into_any_element();
        };
        self.columns = geometry::column_window(
            &self.layout.columns,
            self.columns.start,
            usize::from(self.selection.cursor.column),
            self.viewport[2],
            self.layout.row_header_width,
            char_width,
        );
        let header = self.render_header(family, char_width, cx);
        let rows = self.render_rows(family, char_width, focused, cx);
        let scrollbar = geometry::thumb(
            self.top,
            self.layout.rows,
            self.visible_rows(),
            self.viewport[3],
        )
        .map(|(top, height)| {
            div()
                .absolute()
                .right(px(2.0))
                .top(px(top + self.header_height()))
                .w(px(6.0))
                .h(px(height))
                .rounded_full()
                .bg(cx.theme().muted_foreground.opacity(0.35))
        });
        let measured = Rc::new(StdCell::new(self.viewport));
        let weak = cx.entity().downgrade();
        let header_height = self.header_height();
        super::actions::with_actions(base, cx)
            .on_key_down(cx.listener(Self::on_key_down))
            .on_scroll(cx.listener(Self::on_scroll))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.drag = None),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.drag = None),
            )
            .children(header)
            .children(rows)
            .children(scrollbar)
            .on_prepaint(move |bounds: Bounds<Pixels>, _, cx| {
                // The rows' area: below the header row.
                let next = [
                    f32::from(bounds.origin.x),
                    f32::from(bounds.origin.y) + header_height,
                    f32::from(bounds.size.width),
                    (f32::from(bounds.size.height) - header_height).max(0.0),
                ];
                if !geometry::same_viewport(measured.get(), next) {
                    measured.set(next);
                    // A notify while the window draws is dropped with the frame's dirty views;
                    // update the view after the frame instead.
                    cx.defer(move |cx| {
                        let _ = weak.update(cx, |view, cx| view.set_viewport(next, cx));
                    });
                }
            })
            .into_any_element()
    }

    /// Height of the header row: none when no column has a title.
    pub(super) fn header_height(&self) -> f32 {
        if self
            .layout
            .columns
            .iter()
            .any(|column| !column.title.is_empty())
        {
            ROW_HEIGHT
        } else {
            0.0
        }
    }

    fn render_header(
        &self,
        family: &SharedString,
        char_width: f32,
        cx: &App,
    ) -> Option<AnyElement> {
        if self.header_height() <= 0.0 {
            return None;
        }
        let theme = cx.theme();
        let cells = self
            .layout
            .columns
            .get(self.columns.clone())?
            .iter()
            .map(|column| {
                cell_box(column, char_width)
                    .text_color(theme.muted_foreground)
                    .child(column.title.clone())
                    .into_any_element()
            });
        Some(
            self.row_box(family, char_width, None, cx)
                .border_b_1()
                .border_color(theme.border)
                .children(cells)
                .into_any_element(),
        )
    }

    /// A row with its row header (`None` leaves it empty).
    fn row_box(
        &self,
        family: &SharedString,
        char_width: f32,
        header: Option<&str>,
        cx: &App,
    ) -> creso_kit::Div {
        let theme = cx.theme();
        let width = self.layout.row_header_width;
        let row = div()
            .flex()
            .flex_row()
            .flex_shrink_0()
            .h(px(ROW_HEIGHT))
            .pl(px(PADDING_X))
            .whitespace_nowrap()
            .overflow_hidden()
            .font_family(family.clone())
            .text_size(px(FONT_SIZE))
            .line_height(px(ROW_HEIGHT))
            .text_color(theme.foreground);
        if width == 0 {
            return row;
        }
        row.child(
            div()
                .flex_shrink_0()
                .w(px(f32::from(width) * char_width))
                .mr(px(char_width))
                .overflow_hidden()
                .text_color(theme.muted_foreground)
                .child(header.unwrap_or_default().to_owned()),
        )
    }

    fn render_rows(
        &self,
        family: &SharedString,
        char_width: f32,
        focused: bool,
        cx: &App,
    ) -> Vec<AnyElement> {
        let theme = cx.theme();
        let end = self
            .top
            .saturating_add(self.visible_rows() + 1)
            .min(self.layout.rows);
        let cursor = self.selection.cursor;
        let mut out = Vec::new();
        for index in self.top..end {
            let row = self.cache.row(index);
            let header = row.and_then(|row| row.header.as_deref());
            let cells = self
                .layout
                .columns
                .get(self.columns.clone())
                .unwrap_or_default()
                .iter()
                .enumerate()
                .map(|(column_index, column)| {
                    let column_index =
                        u16::try_from(self.columns.start + column_index).unwrap_or(u16::MAX);
                    let cell = Cell {
                        row: index,
                        column: column_index,
                    };
                    let content = row.and_then(|row| row.cells.get(usize::from(column_index)));
                    let mut element = cell_box(column, char_width);
                    if cell == cursor {
                        element = if focused {
                            element
                                .bg(theme.primary)
                                .text_color(theme.primary_foreground)
                        } else {
                            element.bg(theme.muted_foreground.opacity(0.5))
                        };
                    } else if selected(&self.selection, cell) {
                        element = element.bg(theme.selection);
                    }
                    styled(element, content, cell == cursor && focused, cx).into_any_element()
                });
            out.push(
                self.row_box(family, char_width, header, cx)
                    .children(cells)
                    .into_any_element(),
            );
        }
        out
    }
}

/// The box of one cell: its width and alignment.
fn cell_box(column: &Column, char_width: f32) -> creso_kit::Div {
    let cell = div()
        .flex()
        .flex_shrink_0()
        .overflow_hidden()
        .w(px(f32::from(column.width) * char_width))
        .mr(px(f32::from(column.gap) * char_width));
    match column.align {
        Align::Center => cell.justify_center(),
        Align::End => cell.justify_end(),
        // The start, and alignments of newer SDK versions.
        _ => cell.justify_start(),
    }
}

/// `element` with the text and style of `content`. The cursor keeps its own colors.
fn styled(
    element: creso_kit::Div,
    content: Option<&CellText>,
    cursor: bool,
    cx: &App,
) -> creso_kit::Div {
    let Some(content) = content else {
        return element;
    };
    let style = content.style;
    let mut element = element;
    if !cursor {
        if let Some(color) = style.color {
            element = element.text_color(tone_color(color, cx));
        }
        if let Some(background) = style.background {
            element = element.bg(tone_color(background, cx).opacity(0.3));
        }
    }
    if style.bold {
        element = element.font_weight(FontWeight::BOLD);
    }
    if style.italic {
        element = element.italic();
    }
    if style.underline {
        element = element.underline();
    }
    element.child(content.text.clone())
}
