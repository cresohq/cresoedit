//! Root workspace action registration and event routing.

use gpui_kit::{Context, Div, ExternalPaths, InteractiveElement, Styled, div};

use super::CresoWorkspace;
use crate::actions::{
    AttachSelectionToAgent, CloseWindow, MinimizeWindow, OpenFile, OpenFolder, RefreshExplorer,
    ToggleAgentDock, ToggleAgentFullscreen, ToggleFullscreen, ZoomWindow,
};

impl CresoWorkspace {
    pub(super) fn render_workspace_root(&self, cx: &Context<'_, Self>) -> Div {
        div()
            .relative()
            .track_focus(&self.focus_handle)
            // Capture Escape before the completion list can swallow it as Cancel.
            .capture_key_down(cx.listener(Self::on_escape_key_down))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                this.handle_external_drop(paths, window, cx);
            }))
            .on_action(cx.listener(Self::on_new_tab))
            .on_action(cx.listener(|_this, _: &OpenFile, window, cx| {
                Self::open_file_dialog(window, cx);
            }))
            .on_action(cx.listener(|_this, _: &OpenFolder, window, cx| {
                Self::open_folder_dialog(window, cx);
            }))
            .on_action(cx.listener(Self::on_save_file))
            .on_action(cx.listener(Self::on_save_file_as))
            .on_action(cx.listener(Self::on_close_tab))
            .on_action(cx.listener(Self::on_next_tab))
            .on_action(cx.listener(Self::on_prev_tab))
            .on_action(cx.listener(Self::on_toggle_theme))
            .on_action(
                cx.listener(|this, _: &crate::actions::OpenThemePicker, window, cx| {
                    this.open_theme_picker(window, cx);
                }),
            )
            .on_action(cx.listener(Self::on_toggle_soft_wrap))
            .on_action(cx.listener(Self::on_toggle_autosave))
            .on_action(cx.listener(Self::on_toggle_split_editor))
            .on_action(cx.listener(Self::on_toggle_sidebar))
            .on_action(cx.listener(Self::on_toggle_sidebar_position))
            .on_action(cx.listener(|this, _: &ToggleAgentDock, window, cx| {
                this.toggle_agent_dock(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleAgentFullscreen, window, cx| {
                this.toggle_agent_fullscreen(window, cx);
            }))
            .on_action(cx.listener(|this, _: &AttachSelectionToAgent, window, cx| {
                this.attach_active_editor_context_to_agent(window, cx);
            }))
            .on_action(cx.listener(Self::on_toggle_terminal))
            .on_action(cx.listener(|_this, _: &ToggleFullscreen, window, _cx| {
                window.toggle_fullscreen();
            }))
            .on_action(cx.listener(|_this, _: &MinimizeWindow, window, _cx| {
                window.minimize_window();
            }))
            .on_action(cx.listener(|_this, _: &ZoomWindow, window, _cx| {
                window.zoom_window();
            }))
            .on_action(cx.listener(|this, _: &CloseWindow, window, cx| {
                this.prepare_for_window_close(window, cx);
                window.remove_window();
            }))
            .on_action(cx.listener(Self::on_zoom_in))
            .on_action(cx.listener(Self::on_zoom_out))
            .on_action(cx.listener(Self::on_zoom_reset))
            .on_action(cx.listener(Self::on_open_settings))
            .on_action(cx.listener(Self::on_quick_open))
            .on_action(cx.listener(Self::on_search_in_file))
            .on_action(cx.listener(Self::on_focus_project_search))
            .on_action(cx.listener(Self::on_toggle_project_manager))
            .on_action(cx.listener(Self::on_toggle_git_panel))
            .on_action(cx.listener(Self::on_open_branch_switcher))
            .on_action(cx.listener(|this, _: &RefreshExplorer, window, cx| {
                this.refresh_active_project(window, cx);
            }))
            .on_action(cx.listener(Self::on_dismiss_modal))
            .on_action(cx.listener(Self::on_format_document))
            .on_action(cx.listener(Self::on_select_next_occurrence))
            .on_action(cx.listener(Self::on_edit_color_at_cursor))
            .on_action(cx.listener(Self::on_move_line_up))
            .on_action(cx.listener(Self::on_move_line_down))
            .on_action(cx.listener(Self::on_duplicate_line_up))
            .on_action(cx.listener(Self::on_duplicate_line_down))
            .on_action(cx.listener(Self::on_workspace_undo))
            .on_action(cx.listener(Self::on_workspace_redo))
    }
}
