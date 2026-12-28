use super::super::ExplorerPromptKind;
use super::super::external_terminal::terminal_cwd_for_entry;
use super::CresoWorkspace;
use crate::actions::{
    OpenExternalTerminal, OpenIntegratedTerminal, ShowLocalHistory, SidebarCopySelected,
    SidebarDeleteSelected, SidebarDuplicateSelected, SidebarNewFile, SidebarNewFolder,
    SidebarPasteFiles, SidebarRenameSelected,
};
use creso_extensions::addons::command_menus::MenuLocation;
use creso_kit::component::native_menu::NativeMenu;
use creso_kit::{Context, Pixels, Point, Window};
use std::path::Path;

impl CresoWorkspace {
    pub(crate) fn open_sidebar_context_menu(
        &mut self,
        path: &Path,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.explorer.focus_handle.focus(window, cx);
        if !self.explorer.selected_tree_paths.contains(path) {
            self.explorer.selected_tree_paths.clear();
            self.explorer.selected_tree_paths.insert(path.to_path_buf());
            self.explorer.selection_anchor = Some(path.to_path_buf());
        }
        self.explorer.focused_tree_path = Some(path.to_path_buf());
        self.set_path_menu_targets(
            self.collect_selected_sidebar_paths(),
            Some(path.to_path_buf()),
        );
        self.set_launch_terminal_cwd(terminal_cwd_for_entry(
            path,
            self.explorer_path_is_dir(path),
        ));
        cx.notify();

        let count = self.explorer.selected_tree_paths.len().max(1);
        let copy_label = if count > 1 {
            tr!("explorer.context_menu.copy_items", count)
        } else {
            String::from(tr!("common.copy"))
        };
        let duplicate_label = if count > 1 {
            tr!("explorer.context_menu.duplicate_items", count)
        } else {
            String::from(tr!("explorer.context_menu.duplicate"))
        };
        let delete_label = if count > 1 {
            tr!("explorer.context_menu.delete_items", count)
        } else {
            String::from(tr!("common.delete"))
        };

        let mut menu = NativeMenu::new();
        if count == 1 && self.explorer_path_is_dir(path) {
            menu = menu
                .menu(tr!("explorer.shared.new_file"), Box::new(SidebarNewFile))
                .menu(
                    tr!("explorer.shared.new_folder"),
                    Box::new(SidebarNewFolder),
                )
                .separator();
        }
        menu = menu
            .menu(copy_label, Box::new(SidebarCopySelected))
            .menu(tr!("common.paste"), Box::new(SidebarPasteFiles))
            .menu(duplicate_label, Box::new(SidebarDuplicateSelected));
        if count == 1 {
            menu = menu
                .separator()
                .menu(tr!("common.rename"), Box::new(SidebarRenameSelected));
            if !self.explorer_path_is_dir(path) {
                let (label, disabled) =
                    crate::local_history::menu_entry(self.config.local_history.enabled);
                menu = menu.menu_with_disabled(label, disabled, Box::new(ShowLocalHistory));
                menu = super::super::custom_editor::menu::add_open_with(self, path, menu);
            }
            menu = super::super::extensions::command_menus::add_item_commands(
                self,
                menu,
                MenuLocation::Explorer,
                path,
                self.explorer_path_is_dir(path),
            );
        }
        menu = super::super::path_clipboard::add_path_items(menu.separator())
            .separator()
            .menu(
                tr!("explorer.context_menu.open_in_integrated_terminal"),
                Box::new(OpenIntegratedTerminal),
            )
            .menu(
                tr!("explorer.context_menu.open_in_external_terminal"),
                Box::new(OpenExternalTerminal),
            )
            .separator()
            .menu(delete_label, Box::new(SidebarDeleteSelected));
        menu.show(position, window, cx);
    }

    pub(in crate::workspace) fn on_sidebar_rename(
        &mut self,
        _: &SidebarRenameSelected,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if self.modal.explorer_prompt.is_none() && self.explorer.focused_tree_path.is_some() {
            self.begin_explorer_prompt(ExplorerPromptKind::Rename, window, cx);
        }
    }

    pub(in crate::workspace) fn on_sidebar_delete(
        &mut self,
        _: &SidebarDeleteSelected,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.request_delete_selected_entries(window, cx);
    }
}
