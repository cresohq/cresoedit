use super::TerminalGridMetrics;
use crate::actions::TERMINAL_CONTEXT;
use crate::split_view::{EmptyDragView, TerminalResizeDrag};
use crate::workspace::CresoWorkspace;
use creso_core::theme::{DEFAULT_DARK, TerminalAnsiPalette};
use creso_terminal::{TerminalColor, TerminalSnapshot, TerminalSpan};
use gpui_kit::base::ElementExt as _;
use gpui_kit::component::{ActiveTheme, Icon, IconName, Sizable};
use gpui_kit::{
    AppContext, Context, Div, Hsla, InteractiveElement, IntoElement, MouseButton, ParentElement,
    Pixels, StatefulInteractiveElement, Styled, div, px, rems, rgb,
};

struct TerminalRowStyle<'a> {
    default_text: Hsla,
    default_surface: Hsla,
    cursor_surface: Hsla,
    cursor_text: Hsla,
    selection_surface: Hsla,
    line_h: Pixels,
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

impl CresoWorkspace {
    /// Renders the docked bottom terminal panel with top resize seam, session tabs, and VT100 grid.
    pub(crate) fn render_terminal_panel(&self, cx: &Context<'_, Self>) -> Div {
        let theme = cx.theme();
        let panel_bg = theme.sidebar;
        let border_color = theme.border;
        let accent_color = theme.primary;
        let height_px = px(self.config.terminal_height * self.config.ui_scale);
        let snapshot = self.terminal.active_session().map(|sess| sess.snapshot());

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
            .child(self.render_terminal_header(snapshot.as_ref(), cx))
            .child(self.render_terminal_grid(snapshot.as_ref(), cx))
    }

    fn render_terminal_header(
        &self,
        snapshot: Option<&TerminalSnapshot>,
        cx: &Context<'_, Self>,
    ) -> Div {
        let theme = cx.theme();
        let header_bg = theme.sidebar;
        let border_color = theme.border;
        let default_text = theme.foreground;
        let muted_text = theme.muted_foreground;
        let hover_surface = theme.secondary_hover;
        let active_surface = theme.background;
        let active_id = self.terminal.active_tab_id;

        let mut tab_strip = div()
            .flex()
            .flex_row()
            .items_center()
            .flex_1()
            .overflow_hidden()
            .gap_1();

        for tab in &self.terminal.tabs {
            let tab_id = tab.id;
            let is_active = active_id == Some(tab_id);
            let label = tab.label.clone();

            tab_strip = tab_strip.child(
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
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.select_terminal_tab(tab_id, window, cx);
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
                                this.kill_terminal_tab(tab_id, window, cx);
                            }))
                            .child("×"),
                    ),
            );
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
                .hover(move |s| s.bg(hover_surface).text_color(default_text))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.spawn_new_terminal_tab(window, cx);
                }))
                .child("+"),
        );

        let status_hint = match (snapshot, &self.terminal.error) {
            (_, Some(_)) => "Error",
            (Some(snap), None) if !snap.is_alive => "Exited (press Enter to restart)",
            _ => "",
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
            .child(Self::render_terminal_header_actions(status_hint, cx))
    }

    fn render_terminal_header_actions(status_hint: &'static str, cx: &Context<'_, Self>) -> Div {
        let theme = cx.theme();
        let default_text = theme.foreground;
        let muted_text = theme.muted_foreground;
        let hover_surface = theme.secondary_hover;

        let mut row = div().flex().flex_row().items_center().gap_1();
        if !status_hint.is_empty() {
            row = row.child(div().text_xs().text_color(muted_text).child(status_hint));
        }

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
                .on_click(cx.listener(|this, _, window, cx| {
                    this.toggle_terminal(window, cx);
                }))
                .child("×"),
        )
    }

    fn render_terminal_grid(
        &self,
        snapshot: Option<&TerminalSnapshot>,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let palette = crate::app_state::themes(cx)
            .get(self.active_theme_id())
            .map_or(&DEFAULT_DARK.ansi, |s| &s.ansi);
        let panel_bg = theme.sidebar;
        let default_text = theme.foreground;
        let cursor_surface = theme.primary;
        let cursor_text = theme.primary_foreground;
        let selection_surface = theme.primary.opacity(0.35);
        let danger_text = theme.danger;
        let metrics = TerminalGridMetrics::from_ui_scale(self.config.ui_scale);
        let style = TerminalRowStyle {
            default_text,
            default_surface: panel_bg,
            cursor_surface,
            cursor_text,
            selection_surface,
            line_h: px(metrics.line_h),
            palette,
        };
        let selection = self.terminal.selection.filter(|sel| !sel.is_empty());
        let workspace = cx.weak_entity();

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
            .track_focus(&self.terminal.focus_handle)
            .key_context(TERMINAL_CONTEXT)
            .on_action(cx.listener(Self::on_terminal_send_tab))
            .on_action(cx.listener(Self::on_terminal_send_back_tab))
            .flex()
            .flex_col()
            .size_full()
            .overflow_hidden()
            .font_family(theme.mono_font_family.clone())
            .text_size(px(metrics.font_px))
            .line_height(px(metrics.line_h))
            .on_prepaint(move |bounds, _, app| {
                let _ = workspace.update(app, |this, _cx| {
                    this.terminal.canvas_bounds = Some(bounds);
                });
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(Self::handle_terminal_mouse_down),
            )
            .on_mouse_move(cx.listener(Self::handle_terminal_mouse_move))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(Self::handle_terminal_mouse_up),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(Self::handle_terminal_mouse_up),
            )
            .on_key_down(cx.listener(Self::handle_terminal_key_down))
            .on_scroll(cx.listener(Self::handle_terminal_scroll));

        if let Some(err_msg) = &self.terminal.error {
            grid = grid.child(
                div()
                    .text_xs()
                    .text_color(danger_text)
                    .child(err_msg.clone()),
            );
        } else if let Some(snap) = snapshot {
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
                    &style,
                ));
            }
        }

        outer.child(grid)
    }

    fn render_terminal_row(
        spans: &[TerminalSpan],
        cursor_col: Option<usize>,
        selected_cols: Option<(u16, u16)>,
        style: &TerminalRowStyle<'_>,
    ) -> Div {
        let TerminalRowStyle {
            default_text,
            default_surface,
            cursor_surface,
            cursor_text,
            selection_surface,
            line_h,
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

            for ch in span.text.chars() {
                let is_cursor = cursor_col == Some(col_offset);
                let is_selected = match (sel_start, sel_end) {
                    (Some(start), Some(end)) => col_offset >= start && col_offset <= end,
                    _ => false,
                };
                let (glyph_color, fill_color) = if is_cursor {
                    (cursor_text, cursor_surface)
                } else if is_selected {
                    (fg, selection_surface)
                } else {
                    (fg, bg)
                };
                let mut cell = div().text_color(glyph_color).bg(fill_color);
                if span.text_style.bold {
                    cell = cell.font_weight(gpui_kit::FontWeight::BOLD);
                }
                row_div = row_div.child(cell.child(ch.to_string()));
                if is_cursor {
                    cursor_drawn = true;
                }
                col_offset += 1;
            }
        }

        if let Some(c_col) = cursor_col
            && !cursor_drawn
        {
            let pad = c_col.saturating_sub(col_offset);
            for i in 0..pad {
                let col = col_offset + i;
                let is_selected = match (sel_start, sel_end) {
                    (Some(start), Some(end)) => col >= start && col <= end,
                    _ => false,
                };
                let bg = if is_selected {
                    selection_surface
                } else {
                    default_surface
                };
                row_div = row_div.child(div().bg(bg).child(" "));
            }
            row_div = row_div.child(div().bg(cursor_surface).text_color(cursor_text).child(" "));
            col_offset = c_col + 1;
        }

        // Extend selection highlight across trailing empty cells on the row.
        if let (Some(start), Some(end)) = (sel_start, sel_end)
            && end >= col_offset
        {
            let from = col_offset.max(start);
            if from <= end {
                let spaces = end - from + 1;
                row_div = row_div.child(div().bg(selection_surface).child(" ".repeat(spaces)));
            }
        }

        row_div
    }
}
