//! Root workspace action registration and event routing.

use creso_core::{Document, LanguageId, MoveDirection};
use creso_kit::component::input::{Redo, Undo};
use creso_kit::{
    Context, Div, ExternalPaths, Focusable as _, InteractiveElement, Styled, Window, div,
    prelude::FluentBuilder as _,
};

use super::CresoWorkspace;
use crate::actions::{
    ArchiveAgentChat, AttachSelectionToAgent, DuplicateLineDown, DuplicateLineUp, EditWithAgent,
    MinimizeWindow, OpenCresoPilot, OpenFile, OpenFolder, RefreshExplorer, RenameAgentChat,
    ReopenClosedTab, ReportBug, RunSetupWizard, ShowLocalHistory, ToggleAgentChatMark,
    ToggleAgentDock, ToggleAgentFullscreen, ToggleFullscreen, ToggleLineComment, ToggleMinimap,
    ZoomWindow, shortcut_text,
};

impl CresoWorkspace {
    pub(super) fn render_workspace_root(&self, cx: &Context<'_, Self>) -> Div {
        let root = div()
            .relative()
            .track_focus(&self.focus_handle)
            // Capture modal navigation and Escape before editors or completion menus swallow them.
            .capture_key_down(cx.listener(|this, event, window, cx| {
                if this.handle_local_history_key_down(event, window, cx) {
                    return;
                }
                if crate::local_history::handle_turn_undo_key_down(this, event, window, cx) {
                    return;
                }
                if this.handle_definition_picker_key_down(event, window, cx) {
                    return;
                }
                this.on_escape_key_down(event, window, cx);
            }))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                this.handle_external_drop(paths, window, cx);
            }));
        if self.is_away() {
            return super::away::with_actions(root, cx);
        }
        let root = self.with_window_actions(root, cx);
        let root = super::navigation::with_navigation_actions(root, cx);
        let root = Self::with_editor_actions(root, cx);
        let root = Self::attach_sidebar_and_modal_actions(root, cx);
        Self::attach_toolbar_and_tab_actions(root, cx)
    }

    /// The commands of files, tabs, panels, chats, and the window itself.
    fn with_window_actions(&self, root: Div, cx: &Context<'_, Self>) -> Div {
        root.on_action(cx.listener(Self::on_new_tab))
            .on_action(cx.listener(|_this, _: &OpenFile, window, cx| {
                Self::open_file_dialog(window, cx);
            }))
            .on_action(cx.listener(|_this, _: &OpenFolder, window, cx| {
                Self::open_folder_dialog(window, cx);
            }))
            .on_action(cx.listener(Self::on_save_file))
            .on_action(cx.listener(Self::on_save_file_as))
            .on_action(cx.listener(Self::on_close_tab))
            .on_action(cx.listener(Self::on_reopen_closed_tab))
            .on_action(cx.listener(Self::on_next_tab))
            .on_action(cx.listener(Self::on_prev_tab))
            .on_action(cx.listener(Self::on_toggle_theme))
            .on_action(
                cx.listener(|this, _: &crate::actions::OpenThemePicker, window, cx| {
                    this.open_theme_picker(window, cx);
                }),
            )
            .on_action(cx.listener(Self::on_toggle_soft_wrap))
            .on_action(cx.listener(Self::on_toggle_show_whitespace))
            .on_action(cx.listener(|this, _: &ToggleMinimap, _, cx| this.toggle_minimap(cx)))
            .on_action(cx.listener(Self::on_toggle_autosave))
            .on_action(cx.listener(Self::on_toggle_split_editor))
            .on_action(cx.listener(Self::on_toggle_sidebar))
            .on_action(cx.listener(Self::on_toggle_sidebar_position))
            .on_action(cx.listener(|this, _: &ToggleAgentDock, window, cx| {
                this.with_chat(cx, |chat, cx| chat.toggle_chat_sidebar(window, cx));
            }))
            .on_action(cx.listener(|this, _: &ToggleAgentFullscreen, window, cx| {
                this.with_chat(cx, |chat, cx| chat.switch_workspace_view(window, cx));
            }))
            .on_action(cx.listener(|this, _: &OpenCresoPilot, window, cx| {
                this.with_chat(cx, |chat, cx| chat.toggle_pilot_view(window, cx));
            }))
            .on_action(cx.listener(|this, _: &RenameAgentChat, window, cx| {
                this.with_chat(cx, |chat, cx| chat.begin_rename_agent_chat(window, cx));
            }))
            .on_action(cx.listener(|this, _: &ArchiveAgentChat, _, cx| {
                this.with_chat(cx, creso_ui_chat::Chat::archive_context_menu_agent_chat);
            }))
            .on_action(cx.listener(|this, _: &ToggleAgentChatMark, _, cx| {
                this.with_chat(cx, |chat, cx| chat.toggle_context_menu_agent_chat_mark(cx));
            }))
            .on_action(cx.listener(|this, _: &AttachSelectionToAgent, window, cx| {
                this.with_chat(cx, |chat, cx| chat.attach_active_editor_context_to_agent(window, cx));
            }))
            .on_action(cx.listener(Self::on_toggle_terminal))
            .on_action(cx.listener(crate::tasks::on_run_task))
            .on_action(cx.listener(|_this, _: &ToggleFullscreen, window, _cx| {
                window.toggle_fullscreen();
            }))
            .on_action(cx.listener(|_this, _: &MinimizeWindow, window, _cx| {
                window.minimize_window();
            }))
            .on_action(cx.listener(|_this, _: &ZoomWindow, window, _cx| {
                window.zoom_window();
            }))
            .on_action(cx.listener(Self::on_close_window))
            .on_action(cx.listener(Self::on_zoom_in))
            .on_action(cx.listener(Self::on_zoom_out))
            .on_action(cx.listener(Self::on_zoom_reset))
            .on_action(cx.listener(Self::on_open_settings))
            .on_action(cx.listener(Self::on_quick_open))
            .on_action(cx.listener(Self::on_search_in_file))
            .on_action(cx.listener(Self::on_focus_project_search))
            .on_action(cx.listener(Self::on_toggle_project_manager))
            .on_action(cx.listener(Self::on_toggle_git_panel))
            // Unregistered while the Outline is turned off, so the shortcut does nothing and
            // the menu entry is disabled.
            .when(self.config.outline_sidebar, |root| {
                root.on_action(cx.listener(Self::on_toggle_outline_panel))
            })
            .on_action(cx.listener(Self::on_open_branch_switcher))
            .on_action(cx.listener(|this, _: &RefreshExplorer, window, cx| {
                this.refresh_active_project(window, cx);
            }))
            .on_action(cx.listener(Self::on_dismiss_modal))
            .on_action(cx.listener(|this, _: &ShowLocalHistory, window, cx| {
                this.show_context_file_history(window, cx);
            }))
            .on_action(cx.listener(Self::on_workspace_undo))
            .on_action(cx.listener(Self::on_workspace_redo))
    }

    /// Editing commands that act on the focused editor (formatting, cursors, line moves).
    fn with_editor_actions(root: Div, cx: &Context<'_, Self>) -> Div {
        let root = super::remote_project::with_remote_actions(root, cx);
        let root = crate::language_tools::with_actions(root, cx)
            .on_action(cx.listener(Self::on_format_document))
            .on_action(cx.listener(Self::on_select_next_occurrence))
            .on_action(cx.listener(Self::on_select_all_occurrences))
            .on_action(cx.listener(Self::on_edit_color_at_cursor))
            .on_action(cx.listener(Self::on_move_line_up))
            .on_action(cx.listener(Self::on_move_line_down))
            .on_action(cx.listener(Self::on_duplicate_line_up))
            .on_action(cx.listener(Self::on_duplicate_line_down))
            .on_action(cx.listener(Self::on_toggle_line_comment))
            .on_action(cx.listener(|this, _: &EditWithAgent, window, cx| {
                crate::inline_edit::open(this, window, cx);
            }))
            .on_action(cx.listener(|_this, _: &ReportBug, window, cx| {
                crate::bug_report::open(false, window, cx);
            }))
            .on_action(cx.listener(|this, _: &RunSetupWizard, window, cx| {
                this.open_onboarding_wizard(window, cx);
            }));
        let root = super::merge_conflicts::with_actions(root, cx);
        super::fold_commands::with_fold_actions(root, cx)
    }

    pub(super) fn on_duplicate_line_up(
        &mut self,
        _: &DuplicateLineUp,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.duplicate_active_editor_lines(MoveDirection::Up, window, cx);
    }

    pub(super) fn on_duplicate_line_down(
        &mut self,
        _: &DuplicateLineDown,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.duplicate_active_editor_lines(MoveDirection::Down, window, cx);
    }

    pub(super) fn on_reopen_closed_tab(
        &mut self,
        _: &ReopenClosedTab,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.reopen_closed_tab(window, cx);
    }

    pub(super) fn on_toggle_line_comment(
        &mut self,
        _: &ToggleLineComment,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(doc_id) = self.active_focused_doc_id() else {
            return;
        };
        let Some(language) = self
            .tabs
            .document(doc_id)
            .map(creso_core::Document::language)
        else {
            return;
        };
        self.run_line_command(
            |text, anchor, head| {
                creso_core::toggle_line_comment_in_rope(text, anchor, head, language)
            },
            window,
            cx,
        );
    }

    /// Undoes or redoes in the active tab, moving the focus into its editor first.
    fn undo_or_redo(&self, redo: bool, window: &mut Window, cx: &mut Context<'_, Self>) {
        if super::custom_editor::text_tabs::undo(self, redo, cx) {
            return;
        }
        if let Some(doc_id) = self.active_focused_doc_id()
            && let Some(slot) = self.editors.get(&doc_id)
            && !slot.state.read(cx).focus_handle(cx).is_focused(window)
        {
            slot.state.update(cx, |editor, cx| editor.focus(window, cx));
            window.dispatch_action(if redo { Box::new(Redo) } else { Box::new(Undo) }, cx);
        }
    }

    pub(super) fn on_workspace_undo(
        &mut self,
        _: &Undo,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.undo_or_redo(false, window, cx);
    }

    pub(super) fn on_workspace_redo(
        &mut self,
        _: &Redo,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.undo_or_redo(true, window, cx);
    }

    /// Demo tabs for a first look at the editor (File → Open Demo Tabs).
    pub(crate) fn open_demo_tabs(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let demos = [
            ("demo.rs", LanguageId::Rust),
            ("workspace.ts", LanguageId::TypeScript),
            ("ProjectRepository.php", LanguageId::Php),
        ];

        for (name, language) in demos {
            let doc_id = self
                .tabs
                .open_scratch(name, language, language.sample_snippet());
            self.attach_editor_for_document(doc_id, true, window, cx);
            self.layout.open_in_focused(doc_id);
        }

        if let Some(first_id) = self.tabs.documents().first().map(Document::id) {
            self.tabs.select_by_id(first_id);
            let focused = self.layout.focused_pane();
            if let Some(pane) = self.layout.pane_mut(focused) {
                pane.select_doc(first_id);
            }
        }
        self.modal.pending_close = None;
        self.git.clear_active_diff();
        self.focus_active_editor(window, cx);
        self.set_info(shortcut_text(tr_template!(
            "workspace.general.opened_demo_tabs_rust_typescript_php"
        )));
        self.update_window_title(window, cx);
        cx.notify();
    }
}
