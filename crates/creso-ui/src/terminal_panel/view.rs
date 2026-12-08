use std::rc::Rc;

use super::TerminalView;
use super::frames::TerminalFrame;
use super::urls::TerminalUrlHit;
use crate::actions::TERMINAL_CONTEXT;
use crate::split_view::{EmptyDragView, TerminalResizeDrag};
use crate::tasks::TaskTabState;
use creso_core::theme::{DEFAULT_DARK, TerminalAnsiPalette};
use creso_terminal::{TerminalColor, TerminalSnapshot, TerminalSpan};
use gpui_kit::base::ElementExt as _;
use gpui_kit::component::{ActiveTheme, Icon, IconName, Sizable};
use gpui_kit::{
    AppContext, Context, Div, FontFeatures, Hsla, InteractiveElement, IntoElement, MouseButton,
    MouseDownEvent, ParentElement, Pixels, Render, StatefulInteractiveElement, Styled, Window, div,
    px, rems, rgb,
};

struct TerminalRowStyle<'a> {
    default_text: Hsla,
    default_surface: Hsla,
    cursor_surface: Hsla,
    cursor_text: Hsla,
    selection_surface: Hsla,
    link_text: Hsla,
    line_h: Pixels,
    char_w: Pixels,
    palette: &'a TerminalAnsiPalette,
}

/// Resolves a [`TerminalColor`] into a GPUI [`Hsla`] color using an ANSI 16/256/RGB palette.
fn resolve_terminal_color(
    color: TerminalColor,
    default_color: Hsla,
    palette: &TerminalAnsiPalette,
) -> Hsla {
    match color {
        TerminalColor::Default => default_color,
        TerminalColor::Rgb(r, g, b) => {
            let packed = (u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b);
            rgb(packed).into()
        }
        TerminalColor::Indexed(idx) => indexed_ansi_color(idx, palette),
    }
}

fn indexed_ansi_color(idx: u8, palette: &TerminalAnsiPalette) -> Hsla {
    if let Some(hex) = palette.0.get(usize::from(idx)) {
        return rgb(*hex).into();
    }

    if (16..=231).contains(&idx) {
        let cube = idx - 16;
        let r = cube / 36;
        let g = (cube % 36) / 6;
        let b = cube % 6;
        let level = |v: u8| {
            if v == 0 {
                0_u32
            } else {
                55 + u32::from(v) * 40
            }
        };
        let packed = (level(r) << 16) | (level(g) << 8) | level(b);
        return rgb(packed).into();
    }

    let gray = 8 + u32::from(idx.saturating_sub(232)) * 10;
    let packed = (gray << 16) | (gray << 8) | gray;
    rgb(packed).into()
}

impl Render for TerminalView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        render_span!("TerminalView");
        self.render_terminal_panel(cx)
    }
}

impl TerminalView {
    /// Renders the docked bottom terminal panel with top resize seam, session tabs, and VT100 grid.
    fn render_terminal_panel(&self, cx: &Context<'_, Self>) -> Div {
        let theme = cx.theme();
        let panel_bg = theme.sidebar;
        let border_color = theme.border;
        let accent_color = theme.primary;
        let height_px = px(self.layout.terminal_height * self.layout.ui_scale);
        let frame = self.active_frame();
        let snapshot = frame.map(|frame| &frame.snapshot);

        // In-flow 6px interactive drag seam so dragging never drifts out of flex bounds.
        let top_handle = div()
            .id("terminal-resize-handle")
            .flex()
            .items_center()
            .justify_center()
            .w_full()
            .h(px(6.0))
            .flex_shrink_0()
            .cursor_row_resize()
            .bg(panel_bg)
            .hover(move |s| s.bg(accent_color.opacity(0.25)))
            .on_drag(TerminalResizeDrag, |_, _, _, cx| cx.new(|_| EmptyDragView))
            .child(div().w_full().h(px(1.0)).bg(border_color));

        div()
            .flex()
            .flex_col()
            .w_full()
            .h(height_px)
            .flex_shrink_0()
            .bg(panel_bg)
            .child(top_handle)
            .child(self.render_terminal_header(snapshot, cx))
            .child(self.render_terminal_grid(frame, cx))
    }

    fn render_terminal_header(
        &self,
        snapshot: Option<&TerminalSnapshot>,
        cx: &Context<'_, Self>,
    ) -> Div {
        let theme = cx.theme();
        let header_bg = theme.sidebar;
        let border_color = theme.border;
        let muted_text = theme.muted_foreground;
        let hover_surface = theme.secondary_hover;
        let active_id = self.active_tab_id;

        let mut tab_strip = div()
            .flex()
            .flex_row()
            .items_center()
            .flex_1()
            .overflow_hidden()
            .gap_1();

        for tab in &self.tabs {
            tab_strip = tab_strip.child(Self::render_terminal_session_tab(
                tab.id,
                tab.display_label(),
                active_id == Some(tab.id),
                cx,
            ));
        }

        tab_strip = tab_strip.child(
            div()
                .id("terminal-add-session-btn")
                .px_1p5()
                .py_0p5()
                .rounded_sm()
                .cursor_pointer()
                .text_xs()
                .text_color(muted_text)
                .hover(move |s| s.bg(hover_surface).text_color(theme.foreground))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.spawn_new_tab(window, cx);
                }))
                .child("+"),
        );

        let task_state = self.active_tab().and_then(super::TerminalTab::task_state);
        let task_running = task_state.as_ref().is_some_and(TaskTabState::is_running);
        let follow_hint = self.active_tab().and_then(super::TerminalTab::follow_hint);
        let status_hint = match (snapshot, &self.error, &task_state, follow_hint) {
            (_, Some(_), _, _) => "Error".to_owned(),
            (_, None, Some(state), _) => state.status_hint(),
            (_, None, None, Some(hint)) => hint,
            (Some(snap), None, None, None) if !snap.is_alive => {
                "Exited (press Enter to restart)".to_owned()
            }
            _ => String::new(),
        };

        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .h(rems(1.9))
            .px_2()
            .gap_2()
            .bg(header_bg)
            .border_b_1()
            .border_color(border_color)
            .child(tab_strip)
            .child(Self::render_terminal_header_actions(
                status_hint,
                task_running,
                cx,
            ))
    }

    fn render_terminal_session_tab(
        tab_id: u64,
        label: String,
        is_active: bool,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let header_bg = theme.sidebar;
        let default_text = theme.foreground;
        let muted_text = theme.muted_foreground;
        let hover_surface = theme.secondary_hover;
        let active_surface = theme.background;

        div()
            .id(("terminal-session-tab", tab_id))
            .flex()
            .flex_row()
            .items_center()
            .gap_1p5()
            .px_2()
            .py_0p5()
            .rounded_sm()
            .cursor_pointer()
            .text_xs()
            .bg(if is_active { active_surface } else { header_bg })
            .text_color(if is_active { default_text } else { muted_text })
            .hover(move |s| {
                s.bg(if is_active {
                    active_surface
                } else {
                    hover_surface
                })
            })
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    this.open_tab_context_menu(tab_id, event.position, window, cx);
                }),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                this.select_tab(tab_id, window, cx);
            }))
            .child(Icon::new(IconName::SquareTerminal).xsmall())
            .child(label)
            .child(
                div()
                    .id(("terminal-session-kill", tab_id))
                    .px_1()
                    .rounded_sm()
                    .text_xs()
                    .text_color(muted_text)
                    .hover(move |s| s.bg(hover_surface).text_color(default_text))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.kill_tab(tab_id, window, cx);
                    }))
                    .child("×"),
            )
    }

    fn render_terminal_header_actions(
        status_hint: String,
        task_running: bool,
        cx: &Context<'_, Self>,
    ) -> Div {
        let theme = cx.theme();
        let default_text = theme.foreground;
        let muted_text = theme.muted_foreground;
        let hover_surface = theme.secondary_hover;

        let mut row = div().flex().flex_row().items_center().gap_1();
        if !status_hint.is_empty() {
            row = row.child(div().text_xs().text_color(muted_text).child(status_hint));
        }
        if task_running {
            row = row.child(
                Self::header_button("terminal-stop-task-btn", "■ Stop", cx)
                    .on_click(cx.listener(|this, _, _window, _cx| this.stop_active_task())),
            );
        }
        row = row.child(
            Self::header_button("terminal-run-task-btn", "▶ Run Task", cx).on_click(cx.listener(
                |_, _, _window, cx| {
                    cx.emit(super::TerminalViewEvent::RunTaskRequested);
                },
            )),
        );

        row.child(
            div()
                .id("terminal-hide-btn")
                .px_1p5()
                .py_0p5()
                .rounded_sm()
                .cursor_pointer()
                .text_xs()
                .text_color(muted_text)
                .hover(move |s| s.bg(hover_surface).text_color(default_text))
                .on_click(cx.listener(|this, _, _window, cx| {
                    this.request_hide(cx);
                }))
                .child("×"),
        )
    }

    /// Small text button used in the panel header (Run Task, Stop).
    fn header_button(
        id: &'static str,
        label: &'static str,
        cx: &Context<'_, Self>,
    ) -> gpui_kit::Stateful<Div> {
        let theme = cx.theme();
        let default_text = theme.foreground;
        let hover_surface = theme.secondary_hover;
        div()
            .id(id)
            .px_1p5()
            .py_0p5()
            .rounded_sm()
            .cursor_pointer()
            .text_xs()
            .text_color(theme.muted_foreground)
            .hover(move |s| s.bg(hover_surface).text_color(default_text))
            .child(label)
    }

    fn render_terminal_grid(
        &self,
        frame: Option<&TerminalFrame>,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let palette = crate::app_state::themes(cx)
            .get(self.layout.theme_id.as_str())
            .map_or(&DEFAULT_DARK.ansi, |s| &s.ansi);
        let panel_bg = theme.sidebar;
        let default_text = theme.foreground;
        let cursor_surface = theme.primary;
        let cursor_text = theme.primary_foreground;
        let selection_surface = theme.primary.opacity(0.35);
        let link_text = theme.link;
        let danger_text = theme.danger;
        let metrics = self.grid_metrics();
        let style = TerminalRowStyle {
            default_text,
            default_surface: panel_bg,
            cursor_surface,
            cursor_text,
            selection_surface,
            link_text,
            line_h: px(metrics.line_h),
            char_w: px(metrics.char_w),
            palette,
        };
        let selection = self.selection.filter(|sel| !sel.is_empty());
        let canvas_bounds = Rc::clone(&self.canvas_bounds);

        let outer = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.0))
            .w_full()
            .overflow_hidden()
            .bg(panel_bg)
            .px_2p5()
            .py_1p5();

        let mut grid = div()
            .id("terminal-canvas")
            .track_focus(&self.focus_handle)
            .key_context(TERMINAL_CONTEXT)
            .on_action(cx.listener(Self::on_send_tab))
            .on_action(cx.listener(Self::on_send_back_tab))
            .flex()
            .flex_col()
            .size_full()
            .overflow_hidden()
            .font_family(theme.mono_font_family.clone())
            .font_features(FontFeatures::disable_ligatures())
            .text_size(px(metrics.font_px))
            .line_height(px(metrics.line_h))
            .on_prepaint(move |bounds, _, _| {
                canvas_bounds.set(Some(bounds));
            })
            .on_mouse_down(MouseButton::Left, cx.listener(Self::handle_mouse_down))
            .on_mouse_move(cx.listener(Self::handle_mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::handle_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::handle_mouse_up))
            .on_key_down(cx.listener(Self::handle_key_down))
            .on_scroll(cx.listener(Self::handle_scroll));

        if let Some(err_msg) = &self.error {
            grid = grid.child(
                div()
                    .text_xs()
                    .text_color(danger_text)
                    .child(err_msg.clone()),
            );
        } else if let Some(frame) = frame {
            let snap = &frame.snapshot;
            for (row_idx, row) in snap.rows.iter().enumerate() {
                let row_u16 = u16::try_from(row_idx).unwrap_or(u16::MAX);
                let cursor_col = if snap.cursor_visible
                    && snap.scrollback_offset == 0
                    && usize::from(snap.cursor_row) == row_idx
                {
                    Some(usize::from(snap.cursor_col))
                } else {
                    None
                };
                let selected_cols =
                    selection.and_then(|sel| sel.columns_for_row(row_u16, snap.num_cols));
                grid = grid.child(Self::render_terminal_row(
                    &row.spans,
                    cursor_col,
                    selected_cols,
                    frame.links_on_row(row_idx),
                    &style,
                ));
            }
            if let Some(hint) = self
                .active_tab()
                .and_then(super::TerminalTab::empty_follow_hint)
            {
                grid = grid.relative().child(no_output_overlay(hint, cx));
            }
        }

        outer.child(grid)
    }

    fn render_terminal_row(
        spans: &[TerminalSpan],
        cursor_col: Option<usize>,
        selected_cols: Option<(u16, u16)>,
        url_hits: &[TerminalUrlHit],
        style: &TerminalRowStyle<'_>,
    ) -> Div {
        let TerminalRowStyle {
            default_text,
            default_surface,
            cursor_surface,
            cursor_text,
            selection_surface,
            link_text,
            line_h,
            char_w,
            palette,
        } = *style;
        let mut row_div = div()
            .flex()
            .flex_row()
            .items_center()
            .h(line_h)
            .w_full()
            .whitespace_nowrap();

        let mut col_offset = 0usize;
        let mut cursor_drawn = false;
        let sel_start = selected_cols.map(|(s, _)| usize::from(s));
        let sel_end = selected_cols.map(|(_, e)| usize::from(e));

        for span in spans {
            let fg_raw = resolve_terminal_color(span.fg, default_text, palette);
            let bg_raw = resolve_terminal_color(span.bg, default_surface, palette);
            let (fg, bg) = if span.inverse {
                (bg_raw, fg_raw)
            } else {
                (fg_raw, bg_raw)
            };

            if can_batch_span(&span.text, col_offset, cursor_col, selected_cols, url_hits) {
                let cols = u16::try_from(span.text.len()).unwrap_or(u16::MAX);
                row_div = row_div.child(terminal_text(
                    char_w * f32::from(cols),
                    fg,
                    bg,
                    span.text.clone(),
                    span.text_style.bold,
                    span.text_style.underline,
                    false,
                ));
                col_offset += usize::from(cols);
                continue;
            }

            for ch in span.text.chars() {
                let is_cursor = cursor_col == Some(col_offset);
                let is_selected = cell_is_selected(col_offset, sel_start, sel_end);
                let is_url = u16::try_from(col_offset)
                    .is_ok_and(|col| url_hits.iter().any(|hit| hit.contains_col(col)));
                let base_fg = if is_url { link_text } else { fg };
                let (glyph_color, fill_color) = if is_cursor {
                    (cursor_text, cursor_surface)
                } else if is_selected {
                    (base_fg, selection_surface)
                } else {
                    (base_fg, bg)
                };
                row_div = row_div.child(terminal_text(
                    char_w,
                    glyph_color,
                    fill_color,
                    ch.to_string(),
                    span.text_style.bold,
                    is_url || span.text_style.underline,
                    is_url,
                ));
                if is_cursor {
                    cursor_drawn = true;
                }
                col_offset += 1;
            }
        }

        row_div = append_cursor_beyond_content(
            row_div,
            cursor_col,
            cursor_drawn,
            &mut col_offset,
            sel_start,
            sel_end,
            style,
        );
        append_trailing_selection(row_div, col_offset, sel_start, sel_end, style)
    }
}

/// Draw plain monospace runs as a single text element. Keep individual cells for
/// Unicode and spans that need cursor, selection, or link styling.
fn can_batch_span(
    text: &str,
    start: usize,
    cursor: Option<usize>,
    selection: Option<(u16, u16)>,
    links: &[TerminalUrlHit],
) -> bool {
    let columns = start..start + text.len();
    text.len() > 1
        && text.is_ascii()
        && cursor.is_none_or(|cursor| !columns.contains(&cursor))
        && selection.is_none_or(|(first, last)| {
            usize::from(last) < columns.start || usize::from(first) >= columns.end
        })
        && links.iter().all(|link| {
            usize::from(link.end_col) < columns.start || usize::from(link.start_col) >= columns.end
        })
}

const fn cell_is_selected(col: usize, sel_start: Option<usize>, sel_end: Option<usize>) -> bool {
    match (sel_start, sel_end) {
        (Some(start), Some(end)) => col >= start && col <= end,
        _ => false,
    }
}

fn terminal_text(
    width: Pixels,
    fg: Hsla,
    bg: Hsla,
    text: String,
    bold: bool,
    underline: bool,
    clickable: bool,
) -> Div {
    let mut cell = div()
        .w(width)
        .flex_shrink_0()
        .overflow_hidden()
        .text_color(fg)
        .bg(bg);
    if bold {
        cell = cell.font_weight(gpui_kit::FontWeight::BOLD);
    }
    if underline {
        cell = cell.underline();
    }
    if clickable {
        cell = cell.cursor_pointer();
    }
    cell.child(text)
}

/// Dimmed, centered hint over a follow tab whose command has printed nothing yet.
fn no_output_overlay(hint: &'static str, cx: &Context<'_, TerminalView>) -> Div {
    div()
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .text_sm()
        .text_color(cx.theme().muted_foreground)
        .child(hint)
}

fn empty_terminal_cell(char_w: Pixels, bg: Hsla, fg: Option<Hsla>) -> Div {
    let mut cell = div()
        .w(char_w)
        .flex_shrink_0()
        .overflow_hidden()
        .bg(bg)
        .child(" ");
    if let Some(fg) = fg {
        cell = cell.text_color(fg);
    }
    cell
}

fn append_cursor_beyond_content(
    mut row_div: Div,
    cursor_col: Option<usize>,
    cursor_drawn: bool,
    col_offset: &mut usize,
    sel_start: Option<usize>,
    sel_end: Option<usize>,
    style: &TerminalRowStyle<'_>,
) -> Div {
    let Some(c_col) = cursor_col else {
        return row_div;
    };
    if cursor_drawn {
        return row_div;
    }
    let pad = c_col.saturating_sub(*col_offset);
    for i in 0..pad {
        let col = *col_offset + i;
        let bg = if cell_is_selected(col, sel_start, sel_end) {
            style.selection_surface
        } else {
            style.default_surface
        };
        row_div = row_div.child(empty_terminal_cell(style.char_w, bg, None));
    }
    row_div = row_div.child(empty_terminal_cell(
        style.char_w,
        style.cursor_surface,
        Some(style.cursor_text),
    ));
    *col_offset = c_col + 1;
    row_div
}

fn append_trailing_selection(
    row_div: Div,
    col_offset: usize,
    sel_start: Option<usize>,
    sel_end: Option<usize>,
    style: &TerminalRowStyle<'_>,
) -> Div {
    let (Some(start), Some(end)) = (sel_start, sel_end) else {
        return row_div;
    };
    if end < col_offset {
        return row_div;
    }
    let from = col_offset.max(start);
    if from > end {
        return row_div;
    }
    // Selection columns are u16-based, so the span always fits in u16.
    let spaces = u16::try_from(end - from + 1).unwrap_or(u16::MAX);
    let width = px(f32::from(style.char_w) * f32::from(spaces));
    row_div.child(
        div()
            .w(width)
            .flex_shrink_0()
            .overflow_hidden()
            .bg(style.selection_surface),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terminal_panel::urls::TerminalLinkTarget;

    #[test]
    fn batches_plain_output_but_preserves_cell_overlays() {
        let text = "1000000000000";
        assert!(can_batch_span(text, 0, Some(text.len()), None, &[]));
        assert!(!can_batch_span(text, 0, Some(4), None, &[]));
        assert!(!can_batch_span(text, 5, None, Some((3, 5)), &[]));
        assert!(can_batch_span(text, 6, None, Some((3, 5)), &[]));
        assert!(!can_batch_span("序列", 0, None, None, &[]));

        let link = TerminalUrlHit {
            start_col: 4,
            end_col: 8,
            target: TerminalLinkTarget::Url(String::from("https://example.com")),
        };
        assert!(!can_batch_span(text, 0, None, None, &[link]));
    }
}
