use super::CresoWorkspace;

use crate::actions::{
    CloseTab, DismissModal, FocusProjectSearch, MoveLineDown, MoveLineUp, NewTab, NextTab,
    OpenBranchSwitcher, OpenSettings, PrevTab, QuickOpen, SaveFile, SaveFileAs, ToggleGitPanel,
    ToggleProjectManager, ToggleShowWhitespace, ToggleSidebar, ToggleSidebarPosition,
    ToggleSoftWrap, ToggleSplitEditor, ToggleTheme, ZoomIn, ZoomOut, ZoomReset,
};
use crate::git_panel::SidebarTab;
use crate::modals::ActiveModal;
use crate::onboarding::OnboardingCloseRequest;
use creso_core::{LanguageId, MoveDirection, UI_SCALE_STEP};
use gpui_kit::{Context, Focusable as _, KeyDownEvent, Window};

impl CresoWorkspace {
    pub(super) fn on_new_tab(
        &mut self,
        _: &NewTab,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.create_new_tab(LanguageId::Rust, window, cx);
    }

    pub(super) fn on_save_file(
        &mut self,
        _: &SaveFile,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if let Some(doc_id) = self.active_focused_doc_id() {
            self.save_document_explicit(doc_id, false, window, cx);
        }
    }

    pub(super) fn on_save_file_as(
        &mut self,
        _: &SaveFileAs,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if let Some(doc_id) = self.active_focused_doc_id() {
            self.prompt_save_as(doc_id, false, window, cx);
        }
    }

    pub(super) fn on_close_tab(
        &mut self,
        _: &CloseTab,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if self.close_focused_terminal_if_active(window, cx) {
            return;
        }
        if self.git.active_diff.is_some() {
            self.close_diff_view(window, cx);
            return;
        }
        let focused = self.layout.focused_pane();
        if let Some(doc_id) = self.layout.active_document() {
            self.request_close_selected_or_tab(focused, doc_id, window, cx);
        }
    }

    pub(super) fn on_next_tab(
        &mut self,
        _: &NextTab,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let focused = self.layout.focused_pane();
        if let Some(pane) = self.layout.pane_mut(focused) {
            pane.next_tab();
            if let Some(active) = pane.active_doc {
                self.tabs.select_by_id(active);
                self.set_single_tab_selection(focused, active);
            }
        }
        self.drop_inactive_preview_in_pane(focused);
        self.modal.pending_close = None;
        self.git.clear_active_diff();
        self.scroll_active_tab_into_view(focused);
        self.reveal_active_document_in_sidebar(cx);
        self.focus_active_editor(window, cx);
        self.update_window_title(window, cx);
        cx.notify();
    }

    pub(super) fn on_prev_tab(
        &mut self,
        _: &PrevTab,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let focused = self.layout.focused_pane();
        if let Some(pane) = self.layout.pane_mut(focused) {
            pane.prev_tab();
            if let Some(active) = pane.active_doc {
                self.tabs.select_by_id(active);
                self.set_single_tab_selection(focused, active);
            }
        }
        self.drop_inactive_preview_in_pane(focused);
        self.modal.pending_close = None;
        self.git.clear_active_diff();
        self.scroll_active_tab_into_view(focused);
        self.reveal_active_document_in_sidebar(cx);
        self.focus_active_editor(window, cx);
        self.update_window_title(window, cx);
        cx.notify();
    }

    pub(super) fn on_toggle_theme(
        &mut self,
        _: &ToggleTheme,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.toggle_theme(window, cx);
    }

    pub(super) fn on_toggle_soft_wrap(
        &mut self,
        _: &ToggleSoftWrap,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.toggle_soft_wrap(window, cx);
    }

    pub(super) fn on_toggle_show_whitespace(
        &mut self,
        _: &ToggleShowWhitespace,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.toggle_show_whitespace(window, cx);
    }

    pub(super) fn on_toggle_split_editor(
        &mut self,
        _: &ToggleSplitEditor,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.toggle_split_editor(window, cx);
    }

    pub(super) fn on_toggle_sidebar(
        &mut self,
        _: &ToggleSidebar,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.toggle_sidebar(window, cx);
    }

    pub(super) fn on_toggle_sidebar_position(
        &mut self,
        _: &ToggleSidebarPosition,
        _window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.toggle_sidebar_position(cx);
    }

    pub(super) fn on_zoom_in(
        &mut self,
        _: &ZoomIn,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.adjust_ui_scale(UI_SCALE_STEP, window, cx);
    }

    pub(super) fn on_zoom_out(
        &mut self,
        _: &ZoomOut,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.adjust_ui_scale(-UI_SCALE_STEP, window, cx);
    }

    pub(super) fn on_zoom_reset(
        &mut self,
        _: &ZoomReset,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.reset_ui_scale(window, cx);
    }

    pub(super) fn on_open_settings(
        &mut self,
        _: &OpenSettings,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if matches!(self.modal.active, Some(ActiveModal::Settings(_))) {
            self.dismiss_modal(window, cx);
        } else {
            self.open_settings_modal(window, cx);
        }
    }

    pub(super) fn on_quick_open(
        &mut self,
        _: &QuickOpen,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if matches!(self.modal.active, Some(ActiveModal::QuickOpen { .. })) {
            self.dismiss_modal(window, cx);
        } else {
            self.open_quick_open(window, cx);
        }
    }

    pub(super) fn on_focus_project_search(
        &mut self,
        _: &FocusProjectSearch,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.focus_project_search(window, cx);
    }

    pub(super) fn on_toggle_project_manager(
        &mut self,
        _: &ToggleProjectManager,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        match super::sidebar::sidebar_panel_toggle_action(
            self.config.sidebar_visible,
            self.sidebar_tab,
            SidebarTab::Projects,
        ) {
            super::sidebar::SidebarToggleAction::ShowFiles => {
                self.sidebar_tab = SidebarTab::Files;
                self.focus_active_editor(window, cx);
                cx.notify();
            }
            super::sidebar::SidebarToggleAction::OpenTarget => {
                self.open_project_manager(window, cx);
            }
        }
    }

    pub(super) fn on_toggle_git_panel(
        &mut self,
        _: &ToggleGitPanel,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        match super::sidebar::sidebar_panel_toggle_action(
            self.config.sidebar_visible,
            self.sidebar_tab,
            SidebarTab::Git,
        ) {
            super::sidebar::SidebarToggleAction::ShowFiles => {
                self.sidebar_tab = SidebarTab::Files;
                cx.notify();
            }
            super::sidebar::SidebarToggleAction::OpenTarget => {
                self.open_git_panel(window, cx);
            }
        }
    }

    pub(super) fn on_open_branch_switcher(
        &mut self,
        _: &OpenBranchSwitcher,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if matches!(
            self.modal.active,
            Some(ActiveModal::BranchSwitcher { .. } | ActiveModal::CreateBranch(_))
        ) {
            self.dismiss_modal(window, cx);
        } else {
            self.open_branch_switcher(window, cx);
        }
    }

    pub(super) fn on_dismiss_modal(
        &mut self,
        _: &DismissModal,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if self.modal.agent_option_picker.take().is_some() {
            self.focus_agent_prompt_input(window, cx);
            cx.notify();
            return;
        }
        if crate::tasks::close_task_form(self, window, cx) {
            return;
        }
        if matches!(self.modal.active, Some(ActiveModal::Onboarding(_))) {
            self.close_onboarding(OnboardingCloseRequest::Escape, window, cx);
            return;
        }
        if self.modal.active.is_some()
            || self.modal.explorer_prompt.is_some()
            || !self.modal.pending_delete.is_empty()
            || self.git.pending_discard.is_some()
        {
            self.dismiss_modal(window, cx);
        } else if let Some(doc_id) = self.active_focused_doc_id()
            && self
                .editors
                .get(&doc_id)
                .is_some_and(|slot| slot.state.read(cx).search_session().is_active())
        {
            self.close_file_find(doc_id, window, cx);
        } else if !self.dismiss_active_editor_completions(cx) {
            // The global Escape binding wins over the editor's own, so hand Escape on to the
            // focused editor: it collapses extra cursors (⌘D, Select All Occurrences, Alt-click)
            // and closes its hover popover.
            self.forward_escape_to_focused_editor(window, cx);
        }
    }

    fn forward_escape_to_focused_editor(&self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let focused = self.active_focused_doc_id().is_some_and(|doc_id| {
            self.editors
                .get(&doc_id)
                .is_some_and(|slot| slot.state.read(cx).focus_handle(cx).is_focused(window))
        });
        if focused {
            window.dispatch_action(Box::new(gpui_kit::component::input::Escape), cx);
        }
    }

    pub(super) fn on_escape_key_down(
        &self,
        event: &KeyDownEvent,
        _: &Window,
        cx: &mut Context<'_, Self>,
    ) {
        let no_mods = !event.keystroke.modifiers.control
            && !event.keystroke.modifiers.alt
            && !event.keystroke.modifiers.platform;
        if !no_mods || !event.keystroke.key.eq_ignore_ascii_case("escape") {
            return;
        }
        if self.dismiss_active_editor_completions(cx) {
            cx.stop_propagation();
        }
    }

    pub(super) fn on_move_line_up(
        &mut self,
        _: &MoveLineUp,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.move_active_editor_lines(MoveDirection::Up, window, cx);
    }

    pub(super) fn on_move_line_down(
        &mut self,
        _: &MoveLineDown,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.move_active_editor_lines(MoveDirection::Down, window, cx);
    }
}
