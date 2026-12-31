use std::rc::Rc;

use super::TerminalView;
use super::frames::TerminalFrame;
use super::row::{RowOverlays, TerminalRowStyle, render_terminal_row};
use super::run_state::TaskTabState;
use creso_kit::base::ElementExt as _;
use creso_kit::component::{ActiveTheme, Icon, IconName, Sizable};
use creso_kit::{
    AppContext, Context, Div, FontFeatures, InteractiveElement, IntoElement, MouseButton,
    MouseDownEvent, ParentElement, Render, StatefulInteractiveElement, Styled, Window, div, px,
    rems,
};
use creso_terminal::TerminalSnapshot;
use creso_ui_shared::actions::TERMINAL_CONTEXT;
use creso_ui_shared::drag::{EmptyDragView, TerminalResizeDrag};
use creso_ui_shared::render_span;

impl Render for TerminalView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        render_span!("TerminalView");
        // Cell edges are snapped to this window's device pixels, for painting and hit-testing.
        self.scale_factor = window.scale_factor();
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
            .debug_selector(|| String::from("terminal-resize-handle"))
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

        for tab in self.project_tabs() {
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
            (_, Some(_), _, _) => tr!("terminal.terminal_panel.error").to_owned(),
            (_, None, Some(state), _) => state.status_hint(),
            (_, None, None, Some(hint)) => hint,
            (Some(snap), None, None, None) if !snap.is_alive => {
                tr!("terminal.terminal_panel.exited_press_enter_to_restart").to_owned()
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
                Self::header_button(
                    "terminal-stop-task-btn",
                    tr!("terminal.terminal_panel.stop"),
                    cx,
                )
                .on_click(cx.listener(|this, _, _window, _cx| this.stop_active_task())),
            );
        }
        row = row.child(
            Self::header_button(
                "terminal-run-task-btn",
                tr!("terminal.terminal_panel.run_task"),
                cx,
            )
            .on_click(cx.listener(|_, _, _window, cx| {
                cx.emit(super::TerminalViewEvent::RunTaskRequested);
            })),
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
    ) -> creso_kit::Stateful<Div> {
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

    /// Colors and cell size of the grid rows.
    fn row_style<'a>(&self, cx: &'a Context<'_, Self>) -> TerminalRowStyle<'a> {
        let theme = cx.theme();
        let metrics = self.grid_metrics();
        TerminalRowStyle {
            default_text: theme.foreground,
            default_surface: theme.sidebar,
            cursor_surface: theme.primary,
            cursor_text: theme.primary_foreground,
            selection_surface: theme.primary.opacity(0.35),
            // Find match colors.
            match_surface: theme.warning.opacity(0.3),
            current_match_surface: theme.warning.opacity(0.6),
            link_text: theme.link,
            metrics,
            palette: (self.host.ansi_palette)(cx, self.layout.theme_id.as_str()),
        }
    }

    fn sync_canvas_width(&mut self, window: &Window, cx: &mut Context<'_, Self>) {
        if self.sync_grid_size(window, cx) {
            cx.notify();
        }
    }

    fn render_terminal_grid(
        &self,
        frame: Option<&TerminalFrame>,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let panel_bg = theme.sidebar;
        let danger_text = theme.danger;
        let metrics = self.grid_metrics();
        let style = self.row_style(cx);
        let selection = self.selection.filter(|sel| !sel.is_empty());
        let canvas_bounds = Rc::clone(&self.canvas_bounds);
        let terminal = cx.weak_entity();

        let outer = div()
            .relative()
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
            .on_action(cx.listener(Self::on_find_in_terminal))
            .on_action(cx.listener(Self::on_terminal_copy))
            .on_action(cx.listener(Self::on_terminal_paste))
            .on_action(cx.listener(Self::on_terminal_clear))
            .flex()
            .flex_col()
            .size_full()
            .overflow_hidden()
            .font_family(theme.mono_font_family.clone())
            .font_features(FontFeatures::disable_ligatures())
            .text_size(px(metrics.font_px))
            .line_height(px(metrics.line_h))
            .on_prepaint(move |bounds, window, _| {
                // The chat list can change the available width without a window resize.
                let previous = canvas_bounds.replace(Some(bounds));
                if previous.map(|b| b.size.width) != Some(bounds.size.width) {
                    window.on_next_frame(move |window, cx| {
                        terminal
                            .update(cx, |this, cx| this.sync_canvas_width(window, cx))
                            .ok();
                    });
                }
            })
            .on_any_mouse_down(cx.listener(Self::handle_mouse_down))
            .on_mouse_move(cx.listener(Self::handle_mouse_move));
        for button in [MouseButton::Left, MouseButton::Middle, MouseButton::Right] {
            grid = grid
                .on_mouse_up(button, cx.listener(Self::handle_mouse_up))
                .on_mouse_up_out(button, cx.listener(Self::handle_mouse_up));
        }
        grid = grid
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
            // Text row of the top viewport row in the find bar's matches.
            let first_text_row = snap.scrollback_len.saturating_sub(snap.scrollback_offset);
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
                grid = grid.child(render_terminal_row(
                    row_u16,
                    row,
                    RowOverlays {
                        cursor_col,
                        selected_cols,
                        url_hits: frame.links_on_row(row_idx),
                        find_hits: &self.find_hits_on_row(first_text_row + row_idx),
                    },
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

        outer.child(grid).children(self.render_find_bar(cx))
    }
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
