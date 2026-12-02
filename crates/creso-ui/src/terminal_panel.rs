//! Resizable multi-session bottom PTY terminal panel (`Cmd+Y`).

mod grid;
mod keymap;
mod urls;
mod view;

use grid::{
    TerminalGridMetrics, clamp_f32_to_scroll_lines, terminal_canvas_width,
    terminal_panel_chrome_height,
};
use keymap::encode_terminal_key;
use std::sync::Arc;
use std::time::Duration;

use creso_terminal::{TerminalCellPos, TerminalSelectionRange, TerminalSession, TerminalSnapshot};
use gpui_kit::component::ActiveTheme;
use gpui_kit::{
    App, Bounds, ClipboardItem, Context, FocusHandle, KeyDownEvent, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, Pixels, Point, ScrollDelta, ScrollEvent, SharedString, Task,
    TextRun, Window, black, font, px,
};
use tracing::warn;

use crate::actions::{TerminalSendBackTab, TerminalSendTab};
use crate::workspace::CresoWorkspace;

/// Sample used to average a monospace advance from the live text system.
const CHAR_WIDTH_SAMPLE: &str = "0000000000";

/// Measures the advance width of one monospace cell for `font_family` at `font_px`.
fn measure_terminal_char_width(window: &Window, font_family: &str, font_px: f32) -> Option<f32> {
    if !font_px.is_finite() || font_px <= 0.0 || font_family.is_empty() {
        return None;
    }
    let sample = SharedString::from(CHAR_WIDTH_SAMPLE);
    let run = TextRun {
        len: sample.len(),
        font: font(SharedString::from(font_family.to_owned())),
        color: black(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let line = window
        .text_system()
        .shape_line(sample, px(font_px), &[run], None);
    let total = f32::from(line.width());
    if !total.is_finite() || total <= 0.0 {
        return None;
    }
    let char_w = total / 10.0;
    if char_w.is_finite() && char_w > 0.0 {
        Some(char_w)
    } else {
        None
    }
}

/// Lightweight UI polling interval checking each terminal's lock-free atomic revision counter.
const TERMINAL_POLL_INTERVAL: Duration = Duration::from_millis(25);

/// Minimum pointer travel before a click becomes a drag selection (logical pixels).
const SELECTION_DRAG_THRESHOLD: f32 = 2.0;

/// A single live PTY terminal tab inside the bottom terminal panel.
pub(crate) struct TerminalTab {
    pub(crate) id: u64,
    pub(crate) label: String,
    pub(crate) session: Arc<TerminalSession>,
    pub(crate) last_revision: u64,
    pub(crate) last_grid: (u16, u16),
}

/// Runtime state for the integrated multi-session bottom terminal panel.
pub(crate) struct TerminalPanelState {
    pub(crate) tabs: Vec<TerminalTab>,
    pub(crate) active_tab_id: Option<u64>,
    pub(crate) next_tab_id: u64,
    pub(crate) focus_handle: FocusHandle,
    pub(crate) poll_task: Option<Task<()>>,
    pub(crate) error: Option<String>,
    /// Active text selection inside the terminal canvas, if any.
    pub(crate) selection: Option<TerminalSelectionRange>,
    /// `true` while the left mouse button is held and a selection drag is in progress.
    pub(crate) selecting: bool,
    /// Window-space origin of the most recent mouse-down (for drag threshold).
    pub(crate) selection_pointer_origin: Option<Point<Pixels>>,
    /// Latest painted bounds of the interactive terminal canvas (content box).
    pub(crate) canvas_bounds: Option<Bounds<Pixels>>,
    /// Measured monospace cell width from the active UI font, when available.
    pub(crate) measured_char_w: Option<f32>,
}

impl TerminalPanelState {
    pub(crate) const fn new(focus_handle: FocusHandle) -> Self {
        Self {
            tabs: Vec::new(),
            active_tab_id: None,
            next_tab_id: 1,
            focus_handle,
            poll_task: None,
            error: None,
            selection: None,
            selecting: false,
            selection_pointer_origin: None,
            canvas_bounds: None,
            measured_char_w: None,
        }
    }

    pub(crate) fn active_tab(&self) -> Option<&TerminalTab> {
        let active_id = self.active_tab_id?;
        self.tabs.iter().find(|t| t.id == active_id)
    }

    pub(crate) fn active_session(&self) -> Option<&Arc<TerminalSession>> {
        self.active_tab().map(|t| &t.session)
    }

    /// Returns the currently selected terminal text, if the selection is non-empty.
    pub(crate) fn selected_text(&self) -> Option<String> {
        let selection = self.selection?;
        if selection.is_empty() {
            return None;
        }
        let text = self.active_session()?.snapshot().selected_text(selection);
        if text.is_empty() { None } else { Some(text) }
    }

    pub(crate) const fn clear_selection(&mut self) {
        self.selection = None;
        self.selecting = false;
        self.selection_pointer_origin = None;
    }
}

impl CresoWorkspace {
    /// Toggles visibility of the bottom terminal panel (`Cmd+Y`).
    ///
    /// Hiding via `Cmd+Y` keeps running sessions alive; closing a terminal tab via its `×` button
    /// kills and removes that session.
    pub(crate) fn toggle_terminal(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if self.terminal_open {
            self.terminal_open = false;
            self.terminal.clear_selection();
            drop(self.terminal.poll_task.take());
            self.focus_active_editor(window, cx);
            cx.notify();
            return;
        }

        self.terminal_open = true;
        if self.terminal.tabs.is_empty() {
            self.spawn_new_terminal_tab(window, cx);
        } else {
            self.start_terminal_poller(window, cx);
            self.terminal.focus_handle.focus(window, cx);
            cx.notify();
        }
    }

    /// Spawns a new concurrent PTY terminal tab rooted at the active project directory.
    pub(crate) fn spawn_new_terminal_tab(
        &mut self,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let cwd = self
            .project_tree
            .as_ref()
            .map(|idx| idx.root_path.clone())
            .or_else(|| std::env::current_dir().ok());
        self.refresh_terminal_char_width(window, cx);
        let (rows, cols) = self.estimate_terminal_grid(window);
        self.terminal.error = None;

        match TerminalSession::spawn(cwd.as_deref(), rows, cols) {
            Ok(session) => {
                let id = self.terminal.next_tab_id;
                self.terminal.next_tab_id += 1;
                let session = Arc::new(session);
                let rev = session.revision();
                self.terminal.tabs.push(TerminalTab {
                    id,
                    label: String::from("Terminal"),
                    session,
                    last_revision: rev,
                    last_grid: (rows, cols),
                });
                self.terminal.active_tab_id = Some(id);
                self.terminal.clear_selection();
                self.terminal_open = true;
                self.start_terminal_poller(window, cx);
                self.terminal.focus_handle.focus(window, cx);
            }
            Err(err) => {
                warn!(?err, "Failed to spawn PTY terminal session");
                let message = crate::user_error::user_message(
                    crate::user_error::ErrorDomain::Terminal,
                    format!("could not start ({err})"),
                );
                self.terminal.error = Some(message.clone());
                self.set_error(message);
            }
        }
        cx.notify();
    }

    /// Switches to an existing terminal tab and focuses the terminal canvas.
    pub(crate) fn select_terminal_tab(
        &mut self,
        tab_id: u64,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if self.terminal.tabs.iter().any(|t| t.id == tab_id) {
            self.terminal.active_tab_id = Some(tab_id);
            self.terminal.clear_selection();
            self.terminal.focus_handle.focus(window, cx);
            cx.notify();
        }
    }

    /// Kills and removes a terminal tab (dropping its [`TerminalSession`] immediately terminates
    /// the underlying shell process). Closes the panel when the last session is killed.
    pub(crate) fn kill_terminal_tab(
        &mut self,
        tab_id: u64,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(pos) = self.terminal.tabs.iter().position(|t| t.id == tab_id) else {
            return;
        };
        let removed = self.terminal.tabs.remove(pos);
        // Drop explicitly so the PTY child process is terminated immediately.
        drop(removed);

        if self.terminal.tabs.is_empty() {
            self.terminal.active_tab_id = None;
            self.terminal.clear_selection();
            self.terminal_open = false;
            drop(self.terminal.poll_task.take());
            self.focus_active_editor(window, cx);
        } else if self.terminal.active_tab_id == Some(tab_id) {
            let next_idx = pos.min(self.terminal.tabs.len().saturating_sub(1));
            self.terminal.active_tab_id = self.terminal.tabs.get(next_idx).map(|t| t.id);
            self.terminal.clear_selection();
            self.terminal.focus_handle.focus(window, cx);
        }
        cx.notify();
    }

    fn start_terminal_poller(&mut self, window: &Window, cx: &Context<'_, Self>) {
        if self.terminal.poll_task.is_some() {
            return;
        }
        let task = cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(TERMINAL_POLL_INTERVAL).await;
                let keep_going = this.update(cx, |ws, cx| {
                    if !ws.terminal_open || ws.terminal.tabs.is_empty() {
                        ws.terminal.poll_task = None;
                        return false;
                    }
                    let mut changed = false;
                    for tab in &mut ws.terminal.tabs {
                        let rev = tab.session.revision();
                        if rev != tab.last_revision {
                            tab.last_revision = rev;
                            changed = true;
                        }
                    }
                    if changed {
                        // Fresh PTY output invalidates an active selection highlight.
                        if !ws.terminal.selecting {
                            ws.terminal.selection = None;
                        }
                        cx.notify();
                    }
                    true
                });
                match keep_going {
                    Ok(true) => {}
                    Ok(false) | Err(_) => break,
                }
            }
        });
        self.terminal.poll_task = Some(task);
    }

    fn terminal_grid_metrics(&self) -> TerminalGridMetrics {
        let metrics = TerminalGridMetrics::from_ui_scale(self.config.ui_scale);
        self.terminal
            .measured_char_w
            .map_or(metrics, |char_w| metrics.with_char_w(char_w))
    }

    fn refresh_terminal_char_width(&mut self, window: &Window, cx: &App) {
        let family = cx.theme().mono_font_family.to_string();
        let font_px = TerminalGridMetrics::from_ui_scale(self.config.ui_scale).font_px;
        if let Some(char_w) = measure_terminal_char_width(window, &family, font_px) {
            self.terminal.measured_char_w = Some(char_w);
        }
    }

    fn estimate_terminal_grid(&self, window: &Window) -> (u16, u16) {
        let viewport = window.viewport_size();
        let scale = self.config.ui_scale;
        // Match the real center-column width (sidebar + agent dock + resizers +
        // panel padding). Over-counting columns makes long lines clip instead of wrap.
        let show_agent_dock = self.config.agent_dock_visible && !self.agents.fullscreen_open;
        let painted_w = self
            .terminal
            .canvas_bounds
            .map(|bounds| f32::from(bounds.size.width));
        let avail_w = terminal_canvas_width(
            f32::from(viewport.width),
            scale,
            self.config.sidebar_visible,
            self.config.sidebar_width,
            show_agent_dock,
            self.config.agent_dock_width,
            painted_w,
        )
        .max(200.0);
        // Match `render_terminal_panel` chrome (handle + tab strip + padding). Do not
        // reuse a larger stale `canvas_bounds` height — during a vertical drag they lag
        // one frame and would keep too many PTY rows, clipping the bottom line.
        let avail_h = self
            .config
            .terminal_height
            .mul_add(scale, -terminal_panel_chrome_height(scale))
            .max(0.0);

        self.terminal_grid_metrics().grid_size(avail_w, avail_h)
    }

    pub(crate) fn sync_terminal_grid_size(&mut self, window: &Window, cx: &App) {
        if !self.terminal_open {
            return;
        }
        self.refresh_terminal_char_width(window, cx);
        let next_grid = self.estimate_terminal_grid(window);
        for tab in &mut self.terminal.tabs {
            if next_grid != tab.last_grid {
                tab.last_grid = next_grid;
                if let Err(err) = tab.session.resize(next_grid.0, next_grid.1) {
                    warn!(?err, "Terminal PTY resize failed");
                }
            }
        }
    }

    fn write_bytes_to_active_terminal(&mut self, bytes: &[u8]) {
        let Some(session) = self.terminal.active_session().cloned() else {
            return;
        };
        session.scroll_to_bottom();
        if let Err(err) = session.write_bytes(bytes) {
            warn!(?err, "Terminal PTY write failed");
        }
        self.terminal.clear_selection();
    }

    fn on_terminal_send_tab(
        &mut self,
        _: &TerminalSendTab,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        window.prevent_default();
        cx.stop_propagation();
        self.write_bytes_to_active_terminal(b"\t");
    }

    fn on_terminal_send_back_tab(
        &mut self,
        _: &TerminalSendBackTab,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        window.prevent_default();
        cx.stop_propagation();
        self.write_bytes_to_active_terminal(b"\x1b[Z");
    }

    fn copy_terminal_selection(&self, cx: &Context<'_, Self>) -> bool {
        let Some(text) = self.terminal.selected_text() else {
            return false;
        };
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        true
    }

    fn handle_terminal_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let ks = &event.keystroke;
        if ks.modifiers.platform {
            if ks.key == "c" && !ks.modifiers.alt && !ks.modifiers.control {
                if self.copy_terminal_selection(cx) {
                    window.prevent_default();
                    cx.stop_propagation();
                }
                return;
            }
            if ks.key == "v" {
                if let Some(item) = cx.read_from_clipboard()
                    && let Some(text) = item.text()
                    && let Some(session) = self.terminal.active_session().cloned()
                {
                    session.scroll_to_bottom();
                    if let Err(err) = session.write_str(&text) {
                        warn!(?err, "Terminal paste failed");
                    }
                    self.terminal.clear_selection();
                    window.prevent_default();
                    cx.stop_propagation();
                }
                return;
            }
            if ks.key == "k" {
                if let Some(session) = self.terminal.active_session().cloned() {
                    session.clear();
                    self.terminal.clear_selection();
                    cx.notify();
                    window.prevent_default();
                    cx.stop_propagation();
                }
                return;
            }
            return;
        }

        if let Some(bytes) = encode_terminal_key(
            &ks.key,
            ks.key_char.as_deref(),
            ks.modifiers.control,
            ks.modifiers.alt,
            ks.modifiers.shift,
        ) {
            if let Some(tab) = self.terminal.active_tab()
                && !tab.session.is_alive()
                && bytes == b"\r"
            {
                let dead_id = tab.id;
                self.kill_terminal_tab(dead_id, window, cx);
                self.spawn_new_terminal_tab(window, cx);
                window.prevent_default();
                cx.stop_propagation();
                return;
            }
            self.write_bytes_to_active_terminal(&bytes);
            window.prevent_default();
            cx.stop_propagation();
        }
    }

    fn handle_terminal_scroll(
        &mut self,
        event: &ScrollEvent,
        _window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(session) = self.terminal.active_session().cloned() else {
            return;
        };
        let delta_lines = match event.delta {
            ScrollDelta::Lines(pt) => clamp_f32_to_scroll_lines(pt.y),
            ScrollDelta::Pixels(pt) => clamp_f32_to_scroll_lines(f32::from(pt.y) / 18.0),
        };
        if delta_lines != 0 {
            session.scroll_by(delta_lines);
            if !self.terminal.selecting {
                self.terminal.selection = None;
            }
            cx.notify();
        }
    }

    fn terminal_cell_at_pointer(
        &self,
        position: Point<Pixels>,
        snapshot: &TerminalSnapshot,
    ) -> Option<TerminalCellPos> {
        let bounds = self.terminal.canvas_bounds?;
        let local = position - bounds.origin;
        let metrics = self.terminal_grid_metrics();
        Some(metrics.cell_at(
            f32::from(local.x),
            f32::from(local.y),
            snapshot.num_rows,
            snapshot.num_cols,
        ))
    }

    fn handle_terminal_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if event.button != MouseButton::Left {
            return;
        }
        self.terminal.focus_handle.focus(window, cx);
        let Some(snapshot) = self.terminal.active_session().map(|s| s.snapshot()) else {
            return;
        };
        let Some(cell) = self.terminal_cell_at_pointer(event.position, &snapshot) else {
            return;
        };
        // Cmd/Ctrl-click opens URLs or `file:line[:col]` paths immediately.
        if event.modifiers.secondary(cx)
            && !event.modifiers.alt
            && event.click_count == 1
            && let Some(target) = urls::link_at_cell(&snapshot, cell)
        {
            match target {
                urls::TerminalLinkTarget::Url(url) => {
                    tracing::debug!(%url, "opening terminal URL");
                    cx.open_url(&url);
                }
                urls::TerminalLinkTarget::File {
                    raw_path,
                    line,
                    column,
                } => {
                    let project_root = self
                        .project_tree
                        .as_ref()
                        .map(|tree| tree.root_path.as_path());
                    let resolved = urls::resolve_terminal_file_path(&raw_path, project_root);
                    if resolved.is_file() {
                        tracing::debug!(?resolved, line, column, "opening terminal file link");
                        self.open_file_at_location(resolved, line, column, window, cx);
                    }
                }
            }
            self.terminal.clear_selection();
            cx.stop_propagation();
            cx.notify();
            return;
        }
        self.terminal.selection = Some(TerminalSelectionRange::new(cell, cell));
        self.terminal.selecting = true;
        self.terminal.selection_pointer_origin = Some(event.position);
        cx.stop_propagation();
        cx.notify();
    }

    fn handle_terminal_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        _window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if !self.terminal.selecting || !event.dragging() {
            return;
        }
        let Some(snapshot) = self.terminal.active_session().map(|s| s.snapshot()) else {
            return;
        };
        let Some(origin) = self.terminal.selection_pointer_origin else {
            return;
        };
        let dx = f32::from(event.position.x - origin.x).abs();
        let dy = f32::from(event.position.y - origin.y).abs();
        if dx <= SELECTION_DRAG_THRESHOLD && dy <= SELECTION_DRAG_THRESHOLD {
            return;
        }
        let Some(cell) = self.terminal_cell_at_pointer(event.position, &snapshot) else {
            return;
        };
        if let Some(selection) = &mut self.terminal.selection
            && selection.head != cell
        {
            selection.head = cell;
            cx.notify();
        }
    }

    fn handle_terminal_mouse_up(
        &mut self,
        event: &MouseUpEvent,
        _window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if event.button != MouseButton::Left || !self.terminal.selecting {
            return;
        }
        let snapshot = self.terminal.active_session().map(|s| s.snapshot());
        let click_cell = snapshot
            .as_ref()
            .and_then(|snap| self.terminal_cell_at_pointer(event.position, snap));
        if let Some(cell) = click_cell
            && let Some(selection) = &mut self.terminal.selection
        {
            selection.head = cell;
        }
        self.terminal.selecting = false;
        self.terminal.selection_pointer_origin = None;
        let is_plain_click = self
            .terminal
            .selection
            .is_some_and(TerminalSelectionRange::is_empty);
        if is_plain_click {
            self.terminal.selection = None;
            // A click without drag on a URL opens it (no modifier required).
            if let (Some(snap), Some(cell)) = (snapshot.as_ref(), click_cell)
                && let Some(urls::TerminalLinkTarget::Url(url)) = urls::link_at_cell(snap, cell)
            {
                tracing::debug!(%url, "opening terminal URL");
                cx.open_url(&url);
            }
        }
        cx.notify();
    }
}
