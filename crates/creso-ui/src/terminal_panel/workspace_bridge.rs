//! Thin bridge connecting [`CresoWorkspace`] actions and layout state to [`TerminalView`].

use async_channel::Receiver;
use creso_agents::BackgroundTaskState;
use creso_core::theme::DEFAULT_DARK;
use creso_kit::{App, AppContext as _, Context, Entity, Subscription, Window};
use creso_projects::environments::LaunchTarget;
use creso_ui_terminal::{
    FollowedTask, TerminalHost, TerminalLayoutProps, TerminalView, TerminalViewEvent,
};

use crate::actions::ToggleTerminal;
use crate::workspace::CresoWorkspace;

impl CresoWorkspace {
    pub(crate) fn create_terminal_view(
        subscriptions: &mut Vec<Subscription>,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) -> Entity<TerminalView> {
        let terminal = cx.new(|cx| {
            TerminalView::new(
                TerminalHost {
                    shell_environment: |cx, root| {
                        crate::environments::launch_env(cx, root, LaunchTarget::Terminal)
                    },
                    ansi_palette: |cx, theme_id| {
                        crate::app_state::themes(cx)
                            .get(theme_id)
                            .map_or(&DEFAULT_DARK.ansi, |scheme| &scheme.ansi)
                    },
                    spawn_error_message: |error| {
                        crate::user_error::user_message(
                            crate::user_error::ErrorDomain::Terminal,
                            tr!("terminal.workspace_bridge.could_not_start", error),
                        )
                    },
                },
                cx,
            )
        });
        subscriptions.push(cx.subscribe_in(
            &terminal,
            window,
            |this, _, event: &TerminalViewEvent, window, cx| {
                this.handle_terminal_view_event(event, window, cx);
            },
        ));
        terminal
    }

    pub(crate) fn terminal_layout_props(&self) -> TerminalLayoutProps {
        TerminalLayoutProps {
            ui_scale: self.config.ui_scale,
            terminal_height: self.config.terminal_height,
            terminal: self.config.terminal,
            shell: self.config.terminal_shell.clone(),
            sidebar_visible: self.config.sidebar_visible,
            sidebar_width: self.config.sidebar_width,
            show_agent_dock: self.config.agent_dock_visible && !self.agent_fullscreen_open,
            agent_dock_width: self.config.agent_dock_width,
            theme_id: self.active_theme_id().to_owned(),
            project_root: self.explorer.tree.as_ref().map(|idx| idx.root_path.clone()),
        }
    }

    pub(crate) fn on_toggle_terminal(
        &mut self,
        _: &ToggleTerminal,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.toggle_terminal(window, cx);
    }

    /// Toggles visibility of the bottom terminal panel (`Cmd+Y`).
    pub(crate) fn toggle_terminal(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if self.terminal_open {
            self.terminal_open = false;
            self.terminal.update(cx, TerminalView::hide);
            self.focus_active_editor(window, cx);
            cx.notify();
            return;
        }

        let props = self.terminal_layout_props();
        self.terminal_open = true;
        self.terminal
            .update(cx, |term, cx| term.open(props, window, cx));
        cx.notify();
    }

    /// The terminal find bar's remembered queries, for the project session.
    pub(crate) fn terminal_find_history(&self, cx: &App) -> Vec<String> {
        self.terminal.read(cx).find_history().to_vec()
    }

    /// Hands the opened project's remembered queries to the terminal find bar.
    pub(crate) fn restore_terminal_find_history(&self, entries: Vec<String>, cx: &mut App) {
        self.terminal
            .update(cx, |term, _| term.set_find_history(entries));
    }

    /// Opens the find bar of the terminal panel, showing the panel first when it is hidden.
    pub(crate) fn find_in_terminal(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if !self.terminal_open {
            self.toggle_terminal(window, cx);
        }
        self.terminal
            .update(cx, |term, cx| term.open_find(window, cx));
    }

    /// Pushes updated layout/scale/project props into [`TerminalView`] when the panel is visible.
    pub(crate) fn sync_terminal_grid_size(&self, window: &Window, cx: &mut Context<'_, Self>) {
        if !self.terminal_open {
            return;
        }
        let props = self.terminal_layout_props();
        self.terminal
            .update(cx, |term, cx| term.sync_layout(props, window, cx));
    }

    /// Closes the focused terminal tab on `Cmd+W` (or hides the panel if none is open).
    pub(crate) fn close_focused_terminal_if_active(
        &mut self,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> bool {
        if !(self.terminal_open && self.terminal.read(cx).is_focused(window)) {
            return false;
        }
        let killed = self
            .terminal
            .update(cx, |term, cx| term.kill_active_tab(window, cx));
        if !killed {
            self.toggle_terminal(window, cx);
        }
        true
    }

    /// Opens (or focuses) the terminal tab that follows an agent's background command.
    ///
    /// `ended` yields the task's final state (`None` when it already ended).
    pub(crate) fn open_background_output(
        &mut self,
        followed: FollowedTask,
        ended: Option<Receiver<BackgroundTaskState>>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if self.agent_fullscreen_open {
            self.with_chat(cx, |chat, cx| chat.toggle_agent_fullscreen(window, cx));
        }
        let props = self.terminal_layout_props();
        self.terminal_open = true;
        self.terminal.update(cx, |term, cx| {
            term.follow_background_task(followed, ended, props, window, cx);
        });
        cx.notify();
    }

    fn handle_terminal_view_event(
        &mut self,
        event: &TerminalViewEvent,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        match event {
            TerminalViewEvent::HideRequested => {
                if self.terminal_open {
                    self.terminal_open = false;
                    self.focus_active_editor(window, cx);
                    cx.notify();
                }
            }
            TerminalViewEvent::OpenFile { path, line, column } => {
                self.open_file_at_location(path.clone(), *line, *column, window, cx);
            }
            TerminalViewEvent::TabContextMenu { position, cwd } => {
                self.open_terminal_launch_context_menu(cwd.clone(), *position, window, cx);
            }
            TerminalViewEvent::RerunTask(run) => {
                crate::tasks::rerun_task(self, run, window, cx);
            }
            TerminalViewEvent::RunTaskRequested => {
                crate::tasks::open_run_task_picker(self, window, cx);
            }
            TerminalViewEvent::FindHistoryChanged => {
                if self.explorer.tree.is_some() {
                    self.save_active_project_session(cx);
                }
            }
            TerminalViewEvent::Error(message) => {
                self.set_error(message.clone());
                cx.notify();
            }
        }
    }
}
