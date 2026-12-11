//! Resizable multi-session bottom PTY terminal panel (`Cmd+Y`) as an independent GPUI entity.
//!
//! [`TerminalView`] presents bounded snapshots of the visible PTY viewport.

mod background_follow;
mod commands;
mod find;
mod follow_tabs;
mod frames;
mod grid;
mod keymap;
mod measure;
mod mouse;
mod mouse_report;
mod row;
mod task_tabs;
mod urls;
mod view;
mod workspace_bridge;

pub(crate) use background_follow::{BackgroundFollows, FollowEnd, FollowKey, FollowedTask};
use commands::{TerminalCommand, terminal_command};
use grid::{TerminalGridMetrics, terminal_canvas_width, terminal_panel_chrome_height};
use keymap::encode_terminal_key;
use measure::measure_terminal_char_width;
use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use creso_terminal::{TerminalSelectionRange, TerminalSession};
use gpui_kit::component::ActiveTheme;
use gpui_kit::{
    App, Bounds, ClipboardItem, Context, EventEmitter, FocusHandle, Focusable, KeyDownEvent,
    Pixels, Point, SharedString, Task, Window, px,
};
use tracing::warn;

use crate::actions::{TerminalSendBackTab, TerminalSendTab};
use crate::tasks::TaskRun;

/// Minimum pointer travel before a click becomes a drag selection (logical pixels).
const SELECTION_DRAG_THRESHOLD: f32 = 2.0;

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
    /// User clicked the Run Task button in the panel header.
    RunTaskRequested,
    /// Enter in an ended task tab: run that task again with its current saved definition.
    RerunTask(TaskRun),
    /// PTY spawn failed and should also surface in the workspace status notice.
    Error(String),
    /// The find bar remembered a new query: the project session should be saved.
    FindHistoryChanged,
}

/// A single live PTY terminal tab inside the bottom terminal panel.
pub(crate) struct TerminalTab {
    pub(crate) id: u64,
    pub(crate) label: String,
    pub(crate) session: Arc<TerminalSession>,
    frame: Option<frames::TerminalFrame>,
    pub(crate) last_grid: (u16, u16),
    /// The saved task this tab runs (`None` for interactive shells).
    task: Option<TaskRun>,
    /// Liveness last drawn in the tab strip, so the poller notices background tasks ending.
    shown_alive: bool,
    /// The agent background command this read-only tab follows (`None` for other tabs).
    follow: Option<follow_tabs::FollowState>,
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
    /// Mouse buttons and wheel input sent to a program that reports the mouse.
    mouse_report: mouse_report::MouseReport,
    /// Latest painted bounds of the interactive terminal canvas (content box).
    canvas_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// Measured monospace cell width from the active UI font, when available.
    measured_char_w: Option<f32>,
    measured_font: Option<(SharedString, Pixels)>,
    /// Device scale factor of the window that last painted the grid (snaps cell edges).
    scale_factor: f32,
    /// The find bar, while it is open.
    find: Option<find::TerminalFind>,
    /// Find in Terminal queries of the project (newest last), shared by every tab.
    find_history: Vec<String>,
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
            mouse_report: mouse_report::MouseReport::default(),
            canvas_bounds: Rc::default(),
            measured_char_w: None,
            measured_font: None,
            scale_factor: 1.0,
            find: None,
            find_history: Vec::new(),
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
        self.find = None;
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
                let id = self.push_tab(String::from("Terminal"), session, None, (rows, cols));
                self.activate_new_session(id, window, cx);
            }
            Err(err) => self.report_spawn_error(&err, cx),
        }
        cx.notify();
    }

    fn push_tab(
        &mut self,
        label: String,
        session: TerminalSession,
        task: Option<TaskRun>,
        last_grid: (u16, u16),
    ) -> u64 {
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        self.tabs.push(TerminalTab {
            id,
            label,
            session: Arc::new(session),
            frame: None,
            last_grid,
            task,
            shown_alive: true,
            follow: None,
        });
        id
    }

    fn activate_new_session(&mut self, id: u64, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.active_tab_id = Some(id);
        self.clear_selection();
        self.visible = true;
        self.start_poller(window, cx);
        self.focus_handle.focus(window, cx);
    }

    fn report_spawn_error(
        &mut self,
        err: &creso_terminal::TerminalError,
        cx: &mut Context<'_, Self>,
    ) {
        warn!(?err, "Failed to spawn PTY terminal session");
        let message = crate::user_error::user_message(
            crate::user_error::ErrorDomain::Terminal,
            format!("could not start ({err})"),
        );
        self.error = Some(message.clone());
        cx.emit(TerminalViewEvent::Error(message));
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
            self.mouse_report = mouse_report::MouseReport::default();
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
        let metrics = TerminalGridMetrics::from_ui_scale(self.layout.ui_scale)
            .with_scale_factor(self.scale_factor);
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

    /// The active tab's session when it takes keyboard input (not a read-only follow tab).
    fn writable_session(&self) -> Option<Arc<TerminalSession>> {
        self.active_tab()
            .filter(|tab| !tab.is_read_only())
            .map(|tab| Arc::clone(&tab.session))
    }

    fn write_bytes_to_active(&mut self, bytes: &[u8]) {
        let Some(session) = self.writable_session() else {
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
        let style = crate::actions::KeyStyle::current();
        let has_selection = self.selection.is_some_and(|sel| !sel.is_empty());
        match terminal_command(&ks.key, ks.modifiers, style, has_selection) {
            Some(TerminalCommand::Copy) => {
                if self.copy_selection(cx) {
                    if ks.modifiers.control && !ks.modifiers.shift && !ks.modifiers.platform {
                        self.clear_selection();
                        cx.notify();
                    }
                    window.prevent_default();
                    cx.stop_propagation();
                }
                return;
            }
            Some(TerminalCommand::Paste) => {
                if let Some(item) = cx.read_from_clipboard()
                    && let Some(text) = item.text()
                    && let Some(session) = self.writable_session()
                {
                    session.scroll_to_bottom();
                    if let Err(err) = session.paste(&text) {
                        warn!(?err, "Terminal paste failed");
                    }
                    self.clear_selection();
                    window.prevent_default();
                    cx.stop_propagation();
                }
                return;
            }
            Some(TerminalCommand::Clear) => {
                if let Some(session) = self.writable_session() {
                    session.clear();
                    self.clear_selection();
                    cx.notify();
                    window.prevent_default();
                    cx.stop_propagation();
                }
                return;
            }
            Some(TerminalCommand::Ignore) => return,
            None => {}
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
                && !tab.is_read_only()
                && bytes == b"\r"
            {
                if let Some(run) = tab.task.clone() {
                    self.request_rerun(run, cx);
                } else {
                    let dead_id = tab.id;
                    self.kill_tab(dead_id, window, cx);
                    self.spawn_new_tab(window, cx);
                }
                window.prevent_default();
                cx.stop_propagation();
                return;
            }
            self.write_bytes_to_active(&bytes);
            window.prevent_default();
            cx.stop_propagation();
        }
    }
}
