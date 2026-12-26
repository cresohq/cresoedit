//! Quick-open, project manager, git panel, modal selection, dialogs, and external drop.

use std::path::PathBuf;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{
    AppContext, Context, ExternalPaths, PathPromptOptions, ScrollHandle, SharedString, Window,
};
use tracing::warn;

use super::git_ops::GitRemoteFetchScope;
use super::{CresoWorkspace, ExplorerPromptKind};
use crate::app_state;
use crate::git_panel::SidebarTab;
use crate::modals::{ActiveModal, QuickOpenItem};
use crate::onboarding::OnboardingCloseRequest;

impl CresoWorkspace {
    pub(crate) fn open_quick_open(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.open_quick_open_with_prefix("", window, cx);
    }

    pub(crate) fn open_quick_open_with_prefix(
        &mut self,
        initial_prefix: &str,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let prefix = initial_prefix.to_owned();
        let input = cx.new(|cx| {
            let state = InputState::new(window, cx).placeholder(tr!(
                "workspace.modals.files_line_symbol_project_symbol_todo"
            ));
            if prefix.is_empty() {
                state
            } else {
                state.default_value(prefix)
            }
        });
        input.update(cx, |state, cx| state.focus(window, cx));

        let subscription = cx.subscribe_in(
            &input,
            window,
            |this, state, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    let query = state.read(cx).value();
                    if crate::todo_explorer::is_marker_query(&query) {
                        crate::todo_explorer::ensure_scan(this, window, cx);
                    }
                    if query.trim_start().starts_with('>') {
                        crate::workspace_profiles::ensure_loaded(cx);
                    }
                    if let Some(ActiveModal::QuickOpen {
                        selected_index,
                        scroll,
                        ..
                    }) = &mut this.modal.active
                    {
                        *selected_index = 0;
                        scroll.scroll_to_item(0);
                    }
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => {
                    let query = state.read(cx).value().to_string();
                    this.confirm_quick_open_selection(&query, window, cx);
                }
                InputEvent::Focus | InputEvent::Blur => {}
            },
        );

        self.cancel_theme_preview(window, cx);
        self.modal.active = Some(ActiveModal::QuickOpen {
            input,
            selected_index: 0,
            scroll: ScrollHandle::new(),
            _subscription: subscription,
        });
        // Every Quick Open session scans afresh, so markers edited since the last one are current.
        self.modal.todo_explorer.reset();
        if crate::todo_explorer::is_marker_query(initial_prefix) {
            crate::todo_explorer::ensure_scan(self, window, cx);
        }
        if initial_prefix.starts_with('>') {
            crate::workspace_profiles::ensure_loaded(cx);
        }
        cx.notify();
    }

    fn confirm_quick_open_selection(
        &mut self,
        query: &str,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let selected_idx = match &self.modal.active {
            Some(ActiveModal::QuickOpen { selected_index, .. }) => *selected_index,
            _ => 0,
        };
        let mut items = self.quick_open_items(query, cx);
        if items.is_empty() {
            return;
        }
        let clamped = selected_idx.min(items.len().saturating_sub(1));
        match items.swap_remove(clamped) {
            QuickOpenItem::OpenTab(tab) => {
                self.activate_quick_open_tab(tab.doc_id, tab.line, tab.column, window, cx);
            }
            QuickOpenItem::ProjectFile {
                matched,
                line,
                column,
            } => {
                self.dismiss_modal(window, cx);
                self.git.clear_active_diff();
                if let Some(target_line) = line {
                    self.open_file_at_location(
                        matched.full_path,
                        target_line,
                        column.unwrap_or(1),
                        window,
                        cx,
                    );
                } else {
                    crate::workspace::navigation::record_jump_origin(self, cx);
                    self.preview_file(matched.full_path, true, None, window, cx);
                }
            }
            QuickOpenItem::GoToLine { line, column, .. } => {
                self.dismiss_modal(window, cx);
                self.jump_to_line_in_active_editor(line, column, window, cx);
            }
            QuickOpenItem::Symbol {
                symbol,
                in_current_file,
            } => {
                self.dismiss_modal(window, cx);
                if in_current_file {
                    self.jump_to_line_in_active_editor(symbol.line, symbol.column, window, cx);
                } else {
                    self.open_file_at_location(
                        symbol.path.to_path_buf(),
                        symbol.line,
                        symbol.column,
                        window,
                        cx,
                    );
                }
            }
            QuickOpenItem::Marker(hit) => {
                self.dismiss_modal(window, cx);
                crate::todo_explorer::open_marker(self, hit, window, cx);
            }
            QuickOpenItem::Command(command) => command.run(self, window, cx),
            QuickOpenItem::Environment { choice, .. } => {
                self.dismiss_modal(window, cx);
                crate::environments::choose(self, choice, window, cx);
            }
            QuickOpenItem::Profile { choice, .. } => {
                self.dismiss_modal(window, cx);
                crate::workspace_profiles::choose(self, choice, window, cx);
            }
            QuickOpenItem::AddonCommand {
                addon_id, command, ..
            } => {
                self.run_addon_command(&addon_id, command, window, cx);
            }
        }
    }

    pub(crate) fn open_project_manager(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.config.sidebar_visible = true;
        self.sidebar_tab = SidebarTab::Projects;
        Self::refresh_project_existence_async(window, cx);
        self.search
            .project_filter_input
            .update(cx, |input, cx| input.focus(window, cx));
        cx.notify();
    }

    pub(crate) fn open_git_panel(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.config.sidebar_visible = true;
        self.sidebar_tab = SidebarTab::Git;
        self.explorer.focus_handle.focus(window, cx);
        self.refresh_git_with_remote_async(GitRemoteFetchScope::Upstream, window, cx);
        cx.notify();
    }

    /// Pickers that keep their own selection. Returns whether one is open.
    fn move_picker_selection(
        &mut self,
        delta: isize,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> bool {
        match &self.modal.active {
            Some(ActiveModal::RunTask { .. }) => {
                crate::tasks::move_task_picker_selection(self, delta, cx);
            }
            Some(ActiveModal::Problems { .. }) => {
                crate::language_tools::problems::move_selection(self, delta, cx);
            }
            Some(ActiveModal::ThemePicker { .. }) => self.move_theme_selection(delta, window, cx),
            Some(ActiveModal::Navigation(modal)) => modal.move_selection(delta, cx),
            _ => return false,
        }
        true
    }

    pub(crate) fn move_modal_selection(
        &mut self,
        delta: isize,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if self.move_picker_selection(delta, window, cx) {
            return;
        }
        let count = match &self.modal.active {
            Some(ActiveModal::QuickOpen { input, .. }) => {
                let query = input.read(cx).value().to_string();
                self.quick_open_items(&query, cx).len()
            }
            Some(ActiveModal::BranchSwitcher { input, .. }) => {
                self.filtered_branches(&input.read(cx).value()).count()
            }
            Some(ActiveModal::DefinitionPicker { targets, .. }) => targets.len(),
            Some(ActiveModal::LocalHistory(_) | ActiveModal::TurnUndo(_)) => return,
            Some(ActiveModal::Onboarding(state))
                if state.step == crate::onboarding::OnboardingStep::Theme =>
            {
                self.move_onboarding_theme_selection(delta, window, cx);
                return;
            }
            Some(ActiveModal::Onboarding(state))
                if state.step == crate::onboarding::OnboardingStep::Shortcuts =>
            {
                let style =
                    crate::onboarding::shortcut_style_after(self.config.shortcut_style, delta);
                self.set_shortcut_style(style, cx);
                return;
            }
            Some(
                ActiveModal::ColorPicker { .. }
                | ActiveModal::RunTask { .. }
                | ActiveModal::Problems { .. }
                | ActiveModal::Navigation(_)
                | ActiveModal::ThemePicker { .. }
                | ActiveModal::CreateBranch(_)
                | ActiveModal::RenameAgentChat { .. }
                | ActiveModal::Settings(_)
                | ActiveModal::GitDialog(_)
                | ActiveModal::GitProfilePicker { .. }
                | ActiveModal::FormatterInstall { .. }
                | ActiveModal::SshConnect { .. }
                | ActiveModal::ExtensionDialog { .. }
                | ActiveModal::LocalFormatter(_)
                | ActiveModal::Onboarding(_),
            )
            | None => 0,
        };

        if count == 0 {
            return;
        }
        let last = count.saturating_sub(1);
        let apply = |idx: &mut usize| step_selection(idx, delta, last);

        match &mut self.modal.active {
            Some(ActiveModal::QuickOpen {
                selected_index,
                scroll,
                ..
            }) => {
                apply(selected_index);
                scroll.scroll_to_item(*selected_index);
                cx.notify();
            }
            Some(
                ActiveModal::BranchSwitcher {
                    selected_index,
                    scroll,
                    ..
                }
                | ActiveModal::DefinitionPicker {
                    selected_index,
                    scroll,
                    ..
                },
            ) => {
                *selected_index = (*selected_index).min(last);
                apply(selected_index);
                scroll.scroll_to_item(*selected_index);
                cx.notify();
            }
            Some(
                ActiveModal::ThemePicker { .. }
                | ActiveModal::RunTask { .. }
                | ActiveModal::Problems { .. }
                | ActiveModal::Navigation(_)
                | ActiveModal::LocalHistory(_)
                | ActiveModal::TurnUndo(_)
                | ActiveModal::CreateBranch(_)
                | ActiveModal::RenameAgentChat { .. }
                | ActiveModal::ColorPicker { .. }
                | ActiveModal::Settings(_)
                | ActiveModal::GitDialog(_)
                | ActiveModal::GitProfilePicker { .. }
                | ActiveModal::FormatterInstall { .. }
                | ActiveModal::SshConnect { .. }
                | ActiveModal::ExtensionDialog { .. }
                | ActiveModal::LocalFormatter(_)
                | ActiveModal::Onboarding(_),
            )
            | None => {}
        }
    }

    pub(crate) fn dismiss_modal(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if self.git.worktree.root.is_some() && self.branch_modal_id().is_some() {
            return;
        }
        if matches!(self.modal.active, Some(ActiveModal::Onboarding(_))) {
            // Only Finish, Skip, and Escape end the first-run wizard; this keeps it open.
            self.close_onboarding(OnboardingCloseRequest::Dismiss, window, cx);
            return;
        }
        if matches!(
            &self.modal.active,
            Some(ActiveModal::LocalHistory(modal)) if modal.has_return_target()
        ) {
            self.close_local_history_modal(false, window, cx);
            return;
        }
        if matches!(
            &self.modal.active,
            Some(ActiveModal::TurnUndo(modal)) if modal.is_applying()
        ) {
            return;
        }
        if super::formatting::cancel_formatter_install(self, cx) {
            return;
        }
        self.cancel_theme_preview(window, cx);
        super::formatting::remember_formatter_install_choice(self, cx);
        let was_inline_rename = self
            .modal
            .explorer_prompt
            .as_ref()
            .is_some_and(|p| p.kind == ExplorerPromptKind::Rename);
        let return_to_chat = matches!(
            &self.modal.active,
            Some(ActiveModal::Settings(settings)) if settings.skills.return_to_chat
        );
        self.modal.active = None;
        self.modal.todo_explorer.reset();
        self.modal.explorer_prompt = None;
        self.modal.pending_delete.clear();
        self.git.pending_discard = None;
        if was_inline_rename {
            self.explorer.focus_handle.focus(window, cx);
        } else if return_to_chat {
            self.focus_agent_prompt_input(window, cx);
        } else {
            self.focus_active_editor(window, cx);
        }
        cx.notify();
    }

    // --- Drag & Drop (ExternalPaths) ---

    pub(super) fn handle_external_drop(
        &mut self,
        paths: &ExternalPaths,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) {
        let mut files_to_open = Vec::new();
        let mut first_dir: Option<PathBuf> = None;

        for path in paths.paths() {
            #[expect(
                clippy::disallowed_methods,
                reason = "legacy UI-thread I/O: one stat per dropped path"
            )]
            if path.is_dir() {
                if first_dir.is_none() {
                    first_dir = Some(path.clone());
                } else {
                    let _ = app_state::add_or_open_project(path, cx);
                }
            } else if path.is_file() {
                files_to_open.push(path.clone());
            }
        }

        if let Some(dir) = first_dir {
            self.open_project_async(&dir, window, cx);
        }
        if !files_to_open.is_empty() {
            self.open_paths_async(files_to_open, window, cx);
        }
    }
    pub(crate) fn open_folder_dialog(window: &Window, cx: &Context<'_, Self>) {
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(SharedString::from(tr!(
                "workspace.modals.open_project_folder_in_cresoedit"
            ))),
        });

        cx.spawn_in(window, async move |this, cx| {
            let selected = match receiver.await {
                Ok(Ok(Some(paths))) => paths.into_iter().next(),
                Ok(Ok(None)) | Err(_) => return,
                Ok(Err(err)) => {
                    warn!(?err, "Native folder dialog failed");
                    let _ = this.update(cx, |ws, cx| {
                        ws.set_error(tr!("workspace.modals.folder_dialog_failed", err));
                        cx.notify();
                    });
                    return;
                }
            };

            if let Some(folder) = selected {
                let _ = this.update_in(cx, |ws, window, cx| {
                    ws.open_project_async(&folder, window, cx);
                    ws.advance_onboarding_after_project(window, cx);
                });
            }
        })
        .detach();
    }

    pub(super) fn open_file_dialog(window: &Window, cx: &Context<'_, Self>) {
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(SharedString::from(tr!(
                "workspace.modals.open_files_in_cresoedit"
            ))),
        });

        cx.spawn_in(window, async move |this, cx| {
            let selected_paths = match receiver.await {
                Ok(Ok(Some(paths))) => paths,
                Ok(Ok(None)) | Err(_) => return,
                Ok(Err(err)) => {
                    warn!(?err, "Native open file dialog returned an error");
                    let _ = this.update(cx, |ws, cx| {
                        ws.set_error(tr!("workspace.modals.file_dialog_failed", err));
                        cx.notify();
                    });
                    return;
                }
            };

            let _ = this.update_in(cx, |ws, window, cx| {
                ws.open_paths_async(selected_paths, window, cx);
            });
        })
        .detach();
    }
}

/// Moves a list selection by `delta` rows, staying within `0..=last`.
fn step_selection(index: &mut usize, delta: isize, last: usize) {
    *index = if delta < 0 {
        index.saturating_sub(delta.unsigned_abs())
    } else {
        (*index + delta.unsigned_abs()).min(last)
    };
}
