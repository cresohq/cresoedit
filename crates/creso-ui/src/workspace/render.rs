//! Workspace render helpers, status bar, welcome screen, and action attachment.

mod layout;

use crate::workspace::render_cx::RenderCx;
use creso_core::{DocumentId, ImageToolbarPosition};
use creso_kit::InteractiveElement;
use creso_kit::component::ActiveTheme;
use creso_kit::component::input::Search;
use creso_kit::component::native_menu::NativeMenu;
use creso_kit::{
    Context, Div, ParentElement, Pixels, Point, StatefulInteractiveElement, Styled, Window, div,
    px, rems,
};

use super::{CresoWorkspace, ExplorerPromptKind};
use crate::actions::{
    ImageToolbarBottom, ImageToolbarTop, ModalSelectNext, ModalSelectPrev, SidebarExtendNext,
    SidebarExtendPrev, SidebarNewFile, SidebarNewFolder, SidebarSelectNext, SidebarSelectPrev,
    TogglePreviewTabs, ToggleStatusBarAutosave, ToggleStatusBarCursor, ToggleStatusBarEncoding,
    ToggleStatusBarEnvironment, ToggleStatusBarFileDisplay, ToggleStatusBarFilePath,
    ToggleStatusBarGit, ToggleStatusBarGitIdentity, ToggleStatusBarLanguage,
    ToggleStatusBarLineEnding, ToggleStatusBarNotice, ToggleStatusBarSettings,
    ToggleStatusBarSoftWrap, ToggleStatusBarTheme, ToggleStatusBarZoom, ToggleTabCloseButton,
    ToggleTabIcons,
};
use crate::git_panel::{GitPanelSection, SidebarTab};

impl CresoWorkspace {
    pub(super) fn render_dirty_guard_banner(
        &self,
        doc_id: DocumentId,
        cx: &Context<'_, Self>,
    ) -> Option<Div> {
        let doc = self.tabs.document(doc_id)?;
        let theme = cx.theme();
        let banner_surface = theme.secondary;
        let warning_border = theme.warning;
        let body_text = theme.foreground;
        let confirm_surface = theme.primary;
        let confirm_text = theme.primary_foreground;
        let discard_surface = theme.danger;
        let discard_text = theme.danger_foreground;
        let cancel_text = theme.muted_foreground;

        Some(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .px_3()
                .py_2()
                .bg(banner_surface)
                .border_b_1()
                .border_color(warning_border)
                .text_xs()
                .text_color(body_text)
                .child(tr!(
                    "workspace.general.save_changes_to_before_closing",
                    doc = doc.display_name()
                ))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .gap_2()
                        .child(
                            div()
                                .id("dirty-save-close")
                                .px_2()
                                .py_1()
                                .rounded_sm()
                                .cursor_pointer()
                                .bg(confirm_surface)
                                .text_color(confirm_text)
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.save_document_explicit(doc_id, true, window, cx);
                                }))
                                .child(tr!("workspace.general.save_close")),
                        )
                        .child(
                            div()
                                .id("dirty-discard-close")
                                .px_2()
                                .py_1()
                                .rounded_sm()
                                .cursor_pointer()
                                .bg(discard_surface)
                                .text_color(discard_text)
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.force_close_tab(doc_id, window, cx);
                                }))
                                .child(tr!("common.discard")),
                        )
                        .child(
                            div()
                                .id("dirty-cancel-close")
                                .px_2()
                                .py_1()
                                .rounded_sm()
                                .cursor_pointer()
                                .text_color(cancel_text)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.modal.pending_close = None;
                                    this.tab_bar.pending_close_queue.clear();
                                    this.tab_bar.pending_close_pane = None;
                                    cx.notify();
                                }))
                                .child(tr!("common.cancel")),
                        ),
                ),
        )
    }

    pub(crate) fn render_welcome_screen(&self, cx: &RenderCx<'_>) -> Div {
        let theme = cx.theme();
        let heading_text = theme.foreground;
        let muted_text = theme.muted_foreground;

        // Keep welcome chrome inside the editor column so CTAs cannot paint over the
        // agent dock when the center pane is squeezed narrow.
        div()
            .flex()
            .flex_col()
            .flex_1()
            .size_full()
            .min_w(px(0.0))
            .overflow_hidden()
            .items_center()
            .justify_center()
            .gap_4()
            .px_4()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_1()
                    .w_full()
                    .max_w(rems(28.0))
                    .min_w(px(0.0))
                    .children(self.app_icon_image(rems(5.0)))
                    .child(
                        div()
                            .text_2xl()
                            .text_color(heading_text)
                            .child(self.metadata.name()),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(muted_text)
                            .child(tr!("workspace.general.drag_a_folder_into_the_window")),
                    ),
            )
            .child(Self::render_welcome_actions(cx))
            .child(
                div()
                    .w_full()
                    .max_w(rems(28.0))
                    .min_w(px(0.0))
                    .px_2()
                    .text_xs()
                    .text_color(muted_text)
                    .child(crate::actions::shortcut_text(tr_template!(
                        "workspace.general.find_file_terminal_sidebar_move_line"
                    ))),
            )
    }

    fn render_welcome_actions(cx: &RenderCx<'_>) -> Div {
        let theme = cx.theme();
        let cta_surface = theme.primary;
        let cta_text = theme.primary_foreground;
        let alt_surface = theme.secondary;
        let alt_hover = theme.secondary_hover;
        let alt_text = theme.secondary_foreground;

        div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .justify_center()
            .gap_2()
            .w_full()
            .max_w(rems(28.0))
            .min_w(px(0.0))
            .child(
                div()
                    .id("welcome-open-folder")
                    .flex_shrink_0()
                    .px_4()
                    .py_2()
                    .rounded_md()
                    .cursor_pointer()
                    .bg(cta_surface)
                    .text_sm()
                    .text_color(cta_text)
                    .on_click(cx.listener(|_this, _, window, cx| {
                        Self::open_folder_dialog(window, cx);
                    }))
                    .child(crate::actions::shortcut_text(tr_template!(
                        "workspace.general.open_project_folder"
                    ))),
            )
            .child(
                div()
                    .id("welcome-project-manager")
                    .flex_shrink_0()
                    .px_4()
                    .py_2()
                    .rounded_md()
                    .cursor_pointer()
                    .bg(alt_surface)
                    .text_sm()
                    .text_color(alt_text)
                    .hover(move |s| s.bg(alt_hover))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_project_manager(window, cx);
                    }))
                    .child(crate::actions::shortcut_text(tr_template!(
                        "workspace.general.project_manager"
                    ))),
            )
    }

    pub(crate) fn open_status_bar_context_menu(
        &self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let items = self.config.status_bar;
        let mut menu = NativeMenu::new()
            .menu_with_check(
                tr!("workspace.general.git_branch"),
                items.git_branch,
                Box::new(ToggleStatusBarGit),
            )
            .menu_with_check(
                tr!("workspace.general.git_profile"),
                items.git_identity,
                Box::new(ToggleStatusBarGitIdentity),
            )
            .menu_with_check(
                tr!("workspace.general.environment"),
                items.environment,
                Box::new(ToggleStatusBarEnvironment),
            );
        // Extension status items that apply here; they stay listed while hidden.
        for entry in super::extensions::views::status_menu::status_menu_entries(self) {
            menu = menu.menu_with_check(entry.title, entry.shown, Box::new(entry.action));
        }
        // Extension decoration sets, turned off for every file of the extension.
        for (title, shown, action) in
            crate::language_tools::decorations::decoration_menu_entries(self)
        {
            menu = menu.menu_with_check(title, shown, Box::new(action));
        }
        menu.menu_with_check(
            tr!("workspace.general.file_path"),
            items.file_path,
            Box::new(ToggleStatusBarFilePath),
        )
        .menu_with_check(
            tr!("workspace.general.status_messages"),
            items.status_message,
            Box::new(ToggleStatusBarNotice),
        )
        .separator()
        .menu_with_check(
            tr!("workspace.general.cursor_position"),
            items.cursor_position,
            Box::new(ToggleStatusBarCursor),
        )
        .menu_with_check(
            tr!("workspace.general.zoom_level"),
            items.zoom_level,
            Box::new(ToggleStatusBarZoom),
        )
        .menu_with_check(
            tr!("workspace.general.encoding"),
            items.encoding,
            Box::new(ToggleStatusBarEncoding),
        )
        .menu_with_check(
            tr!("workspace.general.line_ending"),
            items.line_ending,
            Box::new(ToggleStatusBarLineEnding),
        )
        .menu_with_check(
            tr!("workspace.general.language"),
            items.language,
            Box::new(ToggleStatusBarLanguage),
        )
        .menu_with_check(
            tr!("workspace.general.autosave"),
            items.autosave,
            Box::new(ToggleStatusBarAutosave),
        )
        .menu_with_check(
            tr!("workspace.general.soft_wrap"),
            items.soft_wrap,
            Box::new(ToggleStatusBarSoftWrap),
        )
        .menu_with_check(
            tr!("workspace.general.file_labels"),
            items.file_display,
            Box::new(ToggleStatusBarFileDisplay),
        )
        .menu_with_check(
            tr!("workspace.general.color_theme"),
            items.theme,
            Box::new(ToggleStatusBarTheme),
        )
        .separator()
        .menu_with_check(
            tr!("workspace.general.settings"),
            items.settings,
            Box::new(ToggleStatusBarSettings),
        )
        .show(position, window, cx);
    }

    pub(super) fn on_search_in_file(
        &mut self,
        _: &Search,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if let Some(doc_id) = self.active_focused_doc_id() {
            self.open_file_find(doc_id, window, cx);
        }
    }

    pub(super) fn attach_sidebar_and_modal_actions(root: Div, cx: &Context<'_, Self>) -> Div {
        let root = root
            .on_action(cx.listener(|this, _: &SidebarNewFile, window, cx| {
                this.begin_explorer_prompt(ExplorerPromptKind::NewFile, window, cx);
            }))
            .on_action(cx.listener(|this, _: &SidebarNewFolder, window, cx| {
                this.begin_explorer_prompt(ExplorerPromptKind::NewDirectory, window, cx);
            }))
            .on_action(cx.listener(Self::on_sidebar_rename))
            .on_action(cx.listener(Self::on_sidebar_delete))
            .on_action(cx.listener(Self::on_reveal_in_finder))
            .on_action(cx.listener(Self::on_open_external_terminal))
            .on_action(cx.listener(Self::on_open_integrated_terminal))
            .on_action(cx.listener(Self::on_sidebar_copy))
            .on_action(cx.listener(Self::on_copy_absolute_path))
            .on_action(cx.listener(Self::on_copy_relative_path))
            .on_action(cx.listener(super::custom_editor::menu::on_open_with_editor))
            .on_action(cx.listener(super::extensions::command_menus::on_run_extension_command))
            .on_action(cx.listener(super::custom_editor::menu::on_open_with_text_editor))
            .on_action(cx.listener(Self::on_copy_path_with_line))
            .on_action(cx.listener(Self::on_sidebar_paste))
            .on_action(cx.listener(Self::on_sidebar_duplicate))
            .on_action(cx.listener(Self::on_git_stage_selected))
            .on_action(cx.listener(Self::on_git_unstage_selected))
            .on_action(cx.listener(Self::on_git_discard_selected))
            .on_action(cx.listener(Self::on_git_ours_selected))
            .on_action(cx.listener(Self::on_git_theirs_selected))
            .on_action(cx.listener(Self::on_git_open_selected))
            .on_action(cx.listener(|this, _: &SidebarSelectPrev, _, cx| {
                this.move_sidebar_selection(-1, false, cx);
            }))
            .on_action(cx.listener(|this, _: &SidebarSelectNext, _, cx| {
                this.move_sidebar_selection(1, false, cx);
            }))
            .on_action(cx.listener(|this, _: &SidebarExtendPrev, _, cx| {
                this.move_sidebar_selection(-1, true, cx);
            }))
            .on_action(cx.listener(|this, _: &SidebarExtendNext, _, cx| {
                this.move_sidebar_selection(1, true, cx);
            }))
            .on_action(cx.listener(|this, _: &ModalSelectPrev, window, cx| {
                this.move_modal_selection(-1, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ModalSelectNext, window, cx| {
                this.move_modal_selection(1, window, cx);
            }));
        Self::attach_status_bar_actions(root, cx)
    }

    pub(super) fn attach_status_bar_actions(root: Div, cx: &Context<'_, Self>) -> Div {
        root.on_action(cx.listener(|this, _: &ToggleStatusBarGit, _, cx| {
            this.config.status_bar.git_branch = !this.config.status_bar.git_branch;
            this.persist_config_async(cx);
            cx.notify();
        }))
        .on_action(cx.listener(|this, _: &ToggleStatusBarGitIdentity, _, cx| {
            this.config.status_bar.git_identity = !this.config.status_bar.git_identity;
            this.persist_config_async(cx);
            cx.notify();
        }))
        .on_action(cx.listener(|this, _: &ToggleStatusBarEnvironment, _, cx| {
            this.config.status_bar.environment = !this.config.status_bar.environment;
            this.persist_config_async(cx);
            cx.notify();
        }))
        .on_action(cx.listener(|this, action, _, cx| {
            super::extensions::views::status_menu::toggle_extension_status_item(this, action, cx);
        }))
        .on_action(cx.listener(|this, action, _, cx| {
            crate::language_tools::decorations::toggle_decoration_set(this, action, cx);
        }))
        .on_action(cx.listener(|this, _: &ToggleStatusBarFilePath, _, cx| {
            this.config.status_bar.file_path = !this.config.status_bar.file_path;
            this.persist_config_async(cx);
            cx.notify();
        }))
        .on_action(cx.listener(|this, _: &ToggleStatusBarNotice, _, cx| {
            this.config.status_bar.status_message = !this.config.status_bar.status_message;
            this.persist_config_async(cx);
            cx.notify();
        }))
        .on_action(cx.listener(|this, _: &ToggleStatusBarCursor, _, cx| {
            this.config.status_bar.cursor_position = !this.config.status_bar.cursor_position;
            this.persist_config_async(cx);
            cx.notify();
        }))
        .on_action(cx.listener(|this, _: &ToggleStatusBarZoom, _, cx| {
            this.config.status_bar.zoom_level = !this.config.status_bar.zoom_level;
            this.persist_config_async(cx);
            cx.notify();
        }))
        .on_action(cx.listener(|this, _: &ToggleStatusBarEncoding, _, cx| {
            this.config.status_bar.encoding = !this.config.status_bar.encoding;
            this.persist_config_async(cx);
            cx.notify();
        }))
        .on_action(cx.listener(|this, _: &ToggleStatusBarLineEnding, _, cx| {
            this.config.status_bar.line_ending = !this.config.status_bar.line_ending;
            this.persist_config_async(cx);
            cx.notify();
        }))
        .on_action(cx.listener(|this, _: &ToggleStatusBarLanguage, _, cx| {
            this.config.status_bar.language = !this.config.status_bar.language;
            this.persist_config_async(cx);
            cx.notify();
        }))
        .on_action(cx.listener(|this, _: &ToggleStatusBarAutosave, _, cx| {
            this.config.status_bar.autosave = !this.config.status_bar.autosave;
            this.persist_config_async(cx);
            cx.notify();
        }))
        .on_action(cx.listener(|this, _: &ToggleStatusBarSoftWrap, _, cx| {
            this.config.status_bar.soft_wrap = !this.config.status_bar.soft_wrap;
            this.persist_config_async(cx);
            cx.notify();
        }))
        .on_action(cx.listener(|this, _: &ToggleStatusBarFileDisplay, _, cx| {
            this.config.status_bar.file_display = !this.config.status_bar.file_display;
            this.persist_config_async(cx);
            cx.notify();
        }))
        .on_action(cx.listener(|this, _: &ToggleStatusBarTheme, _, cx| {
            this.config.status_bar.theme = !this.config.status_bar.theme;
            this.persist_config_async(cx);
            cx.notify();
        }))
        .on_action(cx.listener(|this, _: &ToggleStatusBarSettings, _, cx| {
            this.config.status_bar.settings = !this.config.status_bar.settings;
            this.persist_config_async(cx);
            cx.notify();
        }))
    }

    pub(super) fn attach_toolbar_and_tab_actions(root: Div, cx: &Context<'_, Self>) -> Div {
        root.on_action(cx.listener(|this, _: &ImageToolbarTop, _, cx| {
            this.set_image_toolbar_position(ImageToolbarPosition::Top, cx);
        }))
        .on_action(cx.listener(|this, _: &ImageToolbarBottom, _, cx| {
            this.set_image_toolbar_position(ImageToolbarPosition::Bottom, cx);
        }))
        .on_action(cx.listener(|this, _: &ToggleTabIcons, _, cx| {
            this.toggle_tab_icons(cx);
        }))
        .on_action(cx.listener(|this, _: &ToggleTabCloseButton, _, cx| {
            this.toggle_tab_close_button(cx);
        }))
        .on_action(cx.listener(|this, _: &TogglePreviewTabs, _, cx| {
            this.toggle_preview_tabs(cx);
        }))
        .on_action(cx.listener(Self::on_open_markdown_preview))
        .on_action(cx.listener(Self::on_reopen_with_encoding))
        .on_action(cx.listener(Self::on_save_with_encoding))
        .on_action(cx.listener(crate::environments::on_choose_environment))
    }
}

impl CresoWorkspace {
    pub(super) fn flush_pending_ai_commit_message(
        &mut self,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some((target_repo, message)) = self.git.pending_ai_commit_text.take() else {
            return;
        };
        if let Some(root) = target_repo {
            if let Some(input) = self.git_commit_input_for_root(&root).cloned() {
                input.update(cx, |input, cx| input.set_value(&message, window, cx));
            }
            self.set_git_panel_section_for_root(&root, GitPanelSection::Changes);
        } else {
            self.git
                .commit_input
                .update(cx, |input, cx| input.set_value(&message, window, cx));
            self.git.section = GitPanelSection::Changes;
        }
        self.config.sidebar_visible = true;
        self.sidebar_tab = SidebarTab::Git;
        // Runs during render; the retained sidebar only switches tabs once notified.
        cx.notify();
    }
}
