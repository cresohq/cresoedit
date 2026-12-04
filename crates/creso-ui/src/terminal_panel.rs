//! Resizable multi-session bottom PTY terminal panel (`Cmd+Y`) as an independent GPUI entity.
//!
//! [`TerminalView`] presents bounded snapshots of the visible PTY viewport.

mod frames;
mod grid;
mod keymap;
mod urls;
mod view;
mod workspace_bridge;

use grid::{
    TerminalGridMetrics, clamp_f32_to_scroll_lines, terminal_canvas_width,
    terminal_panel_chrome_height,
};
use keymap::encode_terminal_key;
use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use creso_terminal::{TerminalCellPos, TerminalSelectionRange, TerminalSession, TerminalSnapshot};
use gpui_kit::component::ActiveTheme;
use gpui_kit::{
    App, Bounds, ClipboardItem, Context, EventEmitter, FocusHandle, Focusable, KeyDownEvent,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, ScrollDelta,
    ScrollEvent, SharedString, Task, TextRun, Window, black, font, px,
};
use tracing::warn;

use crate::actions::{TerminalSendBackTab, TerminalSendTab};

/// Sample used to average a monospace advance from the live text system.
const CHAR_WIDTH_SAMPLE: &str = "0000000000";

/// Minimum pointer travel before a click becomes a drag selection (logical pixels).
const SELECTION_DRAG_THRESHOLD: f32 = 2.0;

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

/// Workspace-owned layout and context snapshot synced into [`TerminalView`] on resize/theme/project changes.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct TerminalLayoutProps {
    pub(crate) ui_scale: f32,
    pub(crate) terminal_height: f32,
    pub(crate) sidebar_visible: bool,
    pub(crate) sidebar_width: f32,
    pub(crate) show_agent_dock: bool,
    pub(crate) agent_dock_width: f32,
    pub(crate) theme_id: String,
    pub(crate) project_root: Option<PathBuf>,
}

impl Default for TerminalLayoutProps {
    fn default() -> Self {
        Self {
            ui_scale: 1.0,
            terminal_height: 240.0,
            sidebar_visible: true,
            sidebar_width: 240.0,
            show_agent_dock: false,
            agent_dock_width: 360.0,
            theme_id: String::new(),
            project_root: None,
        }
    }
}

/// Events emitted by [`TerminalView`] back to its owning workspace.
#[derive(Debug, Clone)]
pub(crate) enum TerminalViewEvent {
    /// User clicked the hide button or closed the last terminal session.
    HideRequested,
    /// User Cmd/Ctrl-clicked a verified local `file:line[:col]` link inside terminal output.
    OpenFile {
        path: PathBuf,
        line: usize,
        column: usize,
    },
    /// Right-click on a terminal session tab: open External / Integrated Terminal at `cwd`.
    TabContextMenu {
        position: Point<Pixels>,
        cwd: PathBuf,
    },
    /// PTY spawn failed and should also surface in the workspace status notice.
    Error(String),
}

/// A single live PTY terminal tab inside the bottom terminal panel.
pub(crate) struct TerminalTab {
    pub(crate) id: u64,
    pub(crate) label: String,
    pub(crate) session: Arc<TerminalSession>,
    frame: Option<frames::TerminalFrame>,
    pub(crate) last_grid: (u16, u16),
}

/// Independent GPUI view entity owning the integrated multi-session bottom PTY terminal.
pub(crate) struct TerminalView {
    visible: bool,
    pub(super) layout: TerminalLayoutProps,
    pub(super) tabs: Vec<TerminalTab>,
    pub(super) active_tab_id: Option<u64>,
    next_tab_id: u64,
    pub(super) focus_handle: FocusHandle,
    poll_task: Option<Task<()>>,
    pub(super) error: Option<String>,
    /// Active text selection inside the terminal canvas, if any.
    pub(super) selection: Option<TerminalSelectionRange>,
    /// `true` while the left mouse button is held and a selection drag is in progress.
    selecting: bool,
    /// Window-space origin of the most recent mouse-down (for drag threshold).
    selection_pointer_origin: Option<Point<Pixels>>,
    /// Latest painted bounds of the interactive terminal canvas (content box).
    canvas_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// Measured monospace cell width from the active UI font, when available.
    measured_char_w: Option<f32>,
    measured_font: Option<(SharedString, Pixels)>,
}

impl EventEmitter<TerminalViewEvent> for TerminalView {}

impl Focusable for TerminalView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl TerminalView {
    pub(crate) fn new(cx: &mut Context<'_, Self>) -> Self {
        Self {
            visible: false,
            layout: TerminalLayoutProps::default(),
            tabs: Vec::new(),
            active_tab_id: None,
            next_tab_id: 1,
            focus_handle: cx.focus_handle(),
            poll_task: None,
            error: None,
            selection: None,
            selecting: false,
            selection_pointer_origin: None,
            canvas_bounds: Rc::default(),
            measured_char_w: None,
            measured_font: None,
        }
    }

    pub(crate) fn is_focused(&self, window: &Window) -> bool {
        self.focus_handle.is_focused(window)
    }

    pub(super) fn active_tab(&self) -> Option<&TerminalTab> {
        let active_id = self.active_tab_id?;
        self.tabs.iter().find(|t| t.id == active_id)
    }

    pub(super) fn active_session(&self) -> Option<&Arc<TerminalSession>> {
        self.active_tab().map(|t| &t.session)
    }

    /// Returns the currently selected terminal text, if the selection is non-empty.
    pub(crate) fn selected_text(&self) -> Option<String> {
        let selection = self.selection?;
        if selection.is_empty() {
            return None;
        }
        let text = self.active_frame()?.snapshot.selected_text(selection);
        if text.is_empty() { None } else { Some(text) }
    }

    pub(crate) const fn clear_selection(&mut self) {
        self.selection = None;
        self.selecting = false;
        self.selection_pointer_origin = None;
    }

    /// Stops all PTY sessions and polling when the owning window closes.
    pub(crate) fn shutdown(&mut self) {
        self.tabs.clear();
        drop(self.poll_task.take());
        self.active_tab_id = None;
        self.visible = false;
        self.clear_selection();
        self.error = None;
    }

    /// Reveals the terminal panel, spawning a default shell tab if none exist yet.
    pub(crate) fn open(
        &mut self,
        layout: TerminalLayoutProps,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.layout = layout;
        self.visible = true;
        if self.tabs.is_empty() {
            self.spawn_new_tab(window, cx);
        } else {
            self.sync_grid_size(window, cx);
            self.start_poller(window, cx);
            self.focus_handle.focus(window, cx);
            cx.notify();
        }
    }

    /// Hides the terminal panel while keeping live PTY sessions running in the background.
    pub(crate) fn hide(&mut self, cx: &mut Context<'_, Self>) {
        self.visible = false;
        self.clear_selection();
        drop(self.poll_task.take());
        cx.notify();
    }

    /// Synchronizes workspace layout props and resizes PTY grids when dimensions or scale change.
    pub(crate) fn sync_layout(
        &mut self,
        layout: TerminalLayoutProps,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) {
        let layout_changed = self.layout != layout;
        if layout_changed {
            self.layout = layout;
        }
        if !self.visible {
            return;
        }
        let resized = self.sync_grid_size(window, cx);
        if layout_changed || resized {
            cx.notify();
        }
    }

    /// Kills the active terminal tab (`Cmd+W` while terminal is focused), returning `true` if one existed.
    pub(crate) fn kill_active_tab(
        &mut self,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> bool {
        let Some(active_id) = self.active_tab_id else {
            return false;
        };
        self.kill_tab(active_id, window, cx);
        true
    }

    /// Reveals the panel and spawns a new shell tab rooted at `cwd`.
    pub(crate) fn open_new_tab_at(
        &mut self,
        cwd: PathBuf,
        layout: TerminalLayoutProps,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.layout = layout;
        self.visible = true;
        self.spawn_new_tab_at(Some(cwd), window, cx);
    }

    /// Spawns a new concurrent PTY terminal tab rooted at the active project directory.
    pub(super) fn spawn_new_tab(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.spawn_new_tab_at(None, window, cx);
    }

    /// Spawns a new PTY tab at `cwd`, falling back to the project root / process cwd.
    fn spawn_new_tab_at(
        &mut self,
        cwd: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let cwd = cwd
            .or_else(|| self.layout.project_root.clone())
            .or_else(|| std::env::current_dir().ok());
        self.refresh_char_width(window, cx);
        let (rows, cols) = self.estimate_grid(window);
        self.error = None;

        match TerminalSession::spawn(cwd.as_deref(), rows, cols) {
            Ok(session) => {
                let id = self.next_tab_id;
                self.next_tab_id += 1;
                let session = Arc::new(session);
                self.tabs.push(TerminalTab {
                    id,
                    label: String::from("Terminal"),
                    session,
                    frame: None,
                    last_grid: (rows, cols),
                });
                self.active_tab_id = Some(id);
                self.clear_selection();
                self.visible = true;
                self.start_poller(window, cx);
                self.focus_handle.focus(window, cx);
            }
            Err(err) => {
                warn!(?err, "Failed to spawn PTY terminal session");
                let message = crate::user_error::user_message(
                    crate::user_error::ErrorDomain::Terminal,
                    format!("could not start ({err})"),
                );
                self.error = Some(message.clone());
                cx.emit(TerminalViewEvent::Error(message));
            }
        }
        cx.notify();
    }

    /// Switches to an existing terminal tab and focuses the terminal canvas.
    pub(super) fn select_tab(
        &mut self,
        tab_id: u64,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if self.tabs.iter().any(|t| t.id == tab_id) {
            self.active_tab_id = Some(tab_id);
            self.clear_selection();
            self.focus_handle.focus(window, cx);
            cx.notify();
        }
    }

    /// Working directory for a session tab (spawn cwd, else project root).
    fn tab_cwd(&self, tab_id: u64) -> Option<PathBuf> {
        let tab = self.tabs.iter().find(|t| t.id == tab_id)?;
        tab.session
            .cwd()
            .map(Path::to_path_buf)
            .or_else(|| self.layout.project_root.clone())
    }

    /// Selects `tab_id` and asks the workspace to show the terminal launch context menu.
    pub(super) fn open_tab_context_menu(
        &mut self,
        tab_id: u64,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.select_tab(tab_id, window, cx);
        let Some(cwd) = self.tab_cwd(tab_id) else {
            return;
        };
        cx.emit(TerminalViewEvent::TabContextMenu { position, cwd });
    }

    /// Kills and removes a terminal tab (dropping its [`TerminalSession`] terminates the shell).
    /// Emits [`TerminalViewEvent::HideRequested`] when the last session is closed.
    pub(super) fn kill_tab(
        &mut self,
        tab_id: u64,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(pos) = self.tabs.iter().position(|t| t.id == tab_id) else {
            return;
        };
        let removed = self.tabs.remove(pos);
        drop(removed);

        if self.tabs.is_empty() {
            self.active_tab_id = None;
            self.clear_selection();
            self.visible = false;
            drop(self.poll_task.take());
            cx.emit(TerminalViewEvent::HideRequested);
        } else if self.active_tab_id == Some(tab_id) {
            let next_idx = pos.min(self.tabs.len().saturating_sub(1));
            self.active_tab_id = self.tabs.get(next_idx).map(|t| t.id);
            self.clear_selection();
            self.focus_handle.focus(window, cx);
        }
        cx.notify();
    }

    pub(super) fn request_hide(&mut self, cx: &mut Context<'_, Self>) {
        self.hide(cx);
        cx.emit(TerminalViewEvent::HideRequested);
    }

    fn grid_metrics(&self) -> TerminalGridMetrics {
        let metrics = TerminalGridMetrics::from_ui_scale(self.layout.ui_scale);
        self.measured_char_w
            .map_or(metrics, |char_w| metrics.with_char_w(char_w))
    }

    fn refresh_char_width(&mut self, window: &Window, cx: &App) {
        let family = &cx.theme().mono_font_family;
        let font_px = TerminalGridMetrics::from_ui_scale(self.layout.ui_scale).font_px;
        if self
            .measured_font
            .as_ref()
            .is_some_and(|(previous, size)| previous == family && *size == px(font_px))
        {
            return;
        }
        self.measured_char_w = measure_terminal_char_width(window, family, font_px);
        self.measured_font = Some((family.clone(), px(font_px)));
    }

    fn estimate_grid(&self, window: &Window) -> (u16, u16) {
        let viewport = window.viewport_size();
        let scale = self.layout.ui_scale;
        let painted_w = self
            .canvas_bounds
            .get()
            .map(|bounds| f32::from(bounds.size.width));
        let avail_w = terminal_canvas_width(
            f32::from(viewport.width),
            scale,
            self.layout.sidebar_visible,
            self.layout.sidebar_width,
            self.layout.show_agent_dock,
            self.layout.agent_dock_width,
            painted_w,
        )
        .max(200.0);
        let avail_h = self
            .layout
            .terminal_height
            .mul_add(scale, -terminal_panel_chrome_height(scale))
            .max(0.0);

        self.grid_metrics().grid_size(avail_w, avail_h)
    }

    fn sync_grid_size(&mut self, window: &Window, cx: &App) -> bool {
        if !self.visible {
            return false;
        }
        self.refresh_char_width(window, cx);
        let next_grid = self.estimate_grid(window);
        let mut resized = false;
        for tab in &mut self.tabs {
            if next_grid != tab.last_grid {
                tab.last_grid = next_grid;
                resized = true;
                if let Err(err) = tab.session.resize(next_grid.0, next_grid.1) {
                    warn!(?err, "Terminal PTY resize failed");
                }
            }
        }
        resized
    }

    fn write_bytes_to_active(&mut self, bytes: &[u8]) {
        let Some(session) = self.active_session().cloned() else {
            return;
        };
        session.scroll_to_bottom();
        if let Err(err) = session.write_bytes(bytes) {
            warn!(?err, "Terminal PTY write failed");
        }
        self.clear_selection();
    }

    pub(super) fn on_send_tab(
        &mut self,
        _: &TerminalSendTab,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        window.prevent_default();
        cx.stop_propagation();
        self.write_bytes_to_active(b"\t");
    }

    pub(super) fn on_send_back_tab(
        &mut self,
        _: &TerminalSendBackTab,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        window.prevent_default();
        cx.stop_propagation();
        self.write_bytes_to_active(b"\x1b[Z");
    }

    fn copy_selection(&self, cx: &Context<'_, Self>) -> bool {
        let Some(text) = self.selected_text() else {
            return false;
        };
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        true
    }

    pub(super) fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let ks = &event.keystroke;
        if ks.modifiers.platform {
            if ks.key == "c" && !ks.modifiers.alt && !ks.modifiers.control {
                if self.copy_selection(cx) {
                    window.prevent_default();
                    cx.stop_propagation();
                }
                return;
            }
            if ks.key == "v" {
                if let Some(item) = cx.read_from_clipboard()
                    && let Some(text) = item.text()
                    && let Some(session) = self.active_session().cloned()
                {
                    session.scroll_to_bottom();
                    if let Err(err) = session.write_str(&text) {
                        warn!(?err, "Terminal paste failed");
                    }
                    self.clear_selection();
                    window.prevent_default();
                    cx.stop_propagation();
                }
                return;
            }
            if ks.key == "k" {
                if let Some(session) = self.active_session().cloned() {
                    session.clear();
                    self.clear_selection();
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
            if let Some(tab) = self.active_tab()
                && !tab.session.is_alive()
                && bytes == b"\r"
            {
                let dead_id = tab.id;
                self.kill_tab(dead_id, window, cx);
                self.spawn_new_tab(window, cx);
                window.prevent_default();
                cx.stop_propagation();
                return;
            }
            self.write_bytes_to_active(&bytes);
            window.prevent_default();
            cx.stop_propagation();
        }
    }

    pub(super) fn handle_scroll(
        &mut self,
        event: &ScrollEvent,
        _window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(session) = self.active_session().cloned() else {
            return;
        };
        let delta_lines = match event.delta {
            ScrollDelta::Lines(pt) => clamp_f32_to_scroll_lines(pt.y),
            ScrollDelta::Pixels(pt) => clamp_f32_to_scroll_lines(f32::from(pt.y) / 18.0),
        };
        if delta_lines != 0 {
            session.scroll_by(delta_lines);
            if !self.selecting && self.selection.take().is_some() {
                cx.notify();
            }
        }
    }

    fn cell_at_pointer(
        &self,
        position: Point<Pixels>,
        snapshot: &TerminalSnapshot,
    ) -> Option<TerminalCellPos> {
        let bounds = self.canvas_bounds.get()?;
        let local = position - bounds.origin;
        let metrics = self.grid_metrics();
        Some(metrics.cell_at(
            f32::from(local.x),
            f32::from(local.y),
            snapshot.num_rows,
            snapshot.num_cols,
        ))
    }

    pub(super) fn handle_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if event.button != MouseButton::Left {
            return;
        }
        self.focus_handle.focus(window, cx);
        let Some(snapshot) = self.active_frame().map(|frame| &frame.snapshot) else {
            return;
        };
        let Some(cell) = self.cell_at_pointer(event.position, snapshot) else {
            return;
        };
        // Cmd/Ctrl-click opens URLs or `file:line[:col]` paths immediately.
        if event.modifiers.secondary(cx)
            && !event.modifiers.alt
            && event.click_count == 1
            && let Some(target) = urls::link_at_cell(snapshot, cell)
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
                    let project_root = self.layout.project_root.clone();
                    cx.spawn_in(window, async move |this, cx| {
                        let resolved = cx
                            .background_executor()
                            .spawn(
                                #[expect(
                                    clippy::disallowed_methods,
                                    reason = "runs on the background executor"
                                )]
                                async move {
                                    let candidate = urls::resolve_terminal_file_path(
                                        &raw_path,
                                        project_root.as_deref(),
                                    );
                                    candidate.is_file().then_some(candidate)
                                },
                            )
                            .await;
                        if let Some(path) = resolved {
                            tracing::debug!(?path, line, column, "opening terminal file link");
                            let _ = this.update(cx, |_, cx| {
                                cx.emit(TerminalViewEvent::OpenFile { path, line, column });
                            });
                        }
                    })
                    .detach();
                }
            }
            self.clear_selection();
            cx.stop_propagation();
            cx.notify();
            return;
        }
        self.selection = Some(TerminalSelectionRange::new(cell, cell));
        self.selecting = true;
        self.selection_pointer_origin = Some(event.position);
        cx.stop_propagation();
        cx.notify();
    }

    pub(super) fn handle_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        _window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if !self.selecting || !event.dragging() {
            return;
        }
        let Some(snapshot) = self.active_frame().map(|frame| &frame.snapshot) else {
            return;
        };
        let Some(origin) = self.selection_pointer_origin else {
            return;
        };
        let dx = f32::from(event.position.x - origin.x).abs();
        let dy = f32::from(event.position.y - origin.y).abs();
        if dx <= SELECTION_DRAG_THRESHOLD && dy <= SELECTION_DRAG_THRESHOLD {
            return;
        }
        let Some(cell) = self.cell_at_pointer(event.position, snapshot) else {
            return;
        };
        if let Some(selection) = &mut self.selection
            && selection.head != cell
        {
            selection.head = cell;
            cx.notify();
        }
    }

    pub(super) fn handle_mouse_up(
        &mut self,
        event: &MouseUpEvent,
        _window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if event.button != MouseButton::Left || !self.selecting {
            return;
        }
        let click_cell = self
            .active_frame()
            .and_then(|frame| self.cell_at_pointer(event.position, &frame.snapshot));
        if let Some(cell) = click_cell
            && let Some(selection) = &mut self.selection
        {
            selection.head = cell;
        }
        self.selecting = false;
        self.selection_pointer_origin = None;
        let is_plain_click = self.selection.is_some_and(TerminalSelectionRange::is_empty);
        if is_plain_click {
            self.selection = None;
            if let (Some(snap), Some(cell)) =
                (self.active_frame().map(|frame| &frame.snapshot), click_cell)
                && let Some(urls::TerminalLinkTarget::Url(url)) = urls::link_at_cell(snap, cell)
            {
                tracing::debug!(%url, "opening terminal URL");
                cx.open_url(&url);
            }
        }
        cx.notify();
    }
}
