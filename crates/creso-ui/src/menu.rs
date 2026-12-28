//! The application menus (`CresoEdit`, `File`, `Edit`, `View`, `Window`, `Help`): the native menu
//! bar on macOS and the menu of the in-window menu button on Linux and Windows.

use creso_core::APP_NAME;
use creso_kit::base::input::{AddCursorAbove, AddCursorBelow};
use creso_kit::component::input::{Copy, Cut, Paste, Redo, Search, SelectAll, Undo};
use creso_kit::component::native_menu::NativeMenu;
use creso_kit::{App, Menu, MenuItem, OsAction, SystemMenuType};

use crate::actions::{
    AttachSelectionToAgent, CloseTab, CloseWindow, DuplicateLineDown, DuplicateLineUp,
    EditWithAgent, FocusProjectSearch, FormatDocument, GoBack, GoForward, MinimizeWindow,
    MoveLineDown, MoveLineUp, NewTab, NewWindow, OpenBranchSwitcher, OpenFile, OpenFolder,
    OpenFolderInNewWindow, OpenSettings, QuickOpen, Quit, ReopenClosedTab, ReportBug,
    RunSetupWizard, SaveFile, SaveFileAs, SelectAllOccurrences, SelectNextOccurrence,
    ToggleAgentDock, ToggleAgentFullscreen, ToggleAutosave, ToggleFullscreen, ToggleGitPanel,
    ToggleLineComment, ToggleMinimap, ToggleOutlinePanel, ToggleProjectManager,
    ToggleShowWhitespace, ToggleSidebar, ToggleSidebarPosition, ToggleSoftWrap, ToggleSplitEditor,
    ToggleTerminal, ToggleTheme, ZoomIn, ZoomOut, ZoomReset, ZoomWindow,
};

/// Registers the native OS menu bar so macOS Settings (`⌘,`), Edit OS actions,
/// View toggles, and Window/Fullscreen controls appear in the native top bar.
pub(crate) fn install_app_menus(cx: &App) {
    cx.set_menus(app_menus());
}

/// Every app menu as one menu for the in-window menu button (Linux, Windows): the menus of the menu bar
/// as submenus, then the application menu's own entries.
pub(crate) fn compact_app_menu() -> NativeMenu {
    NativeMenu::from(Menu::new(APP_NAME).items(compact_menu_items(app_menus())))
}

/// Turns the menu bar into the items of one menu. The first menu is the application menu
/// (Settings, Quit): its entries follow the other menus, without the macOS Services menu.
fn compact_menu_items(menus: Vec<Menu>) -> Vec<MenuItem> {
    let mut menus = menus.into_iter();
    let app_items = menus.next().map_or_else(Vec::new, |menu| menu.items);
    let mut items: Vec<MenuItem> = menus.map(MenuItem::submenu).collect();
    for item in app_items {
        let duplicate_separator = matches!(item, MenuItem::Separator)
            && matches!(items.last(), None | Some(MenuItem::Separator));
        if !matches!(item, MenuItem::SystemMenu(_)) && !duplicate_separator {
            items.push(item);
        }
    }
    items
}

/// The menus of the app, the application menu first.
fn app_menus() -> Vec<Menu> {
    let mut app_items = vec![
        MenuItem::action(tr!("app.menu.settings"), OpenSettings),
        MenuItem::action(
            tr!("app.menu.check_for_updates"),
            crate::updater::CheckForUpdates,
        ),
        MenuItem::separator(),
    ];
    if cfg!(target_os = "macos") {
        app_items.extend([
            MenuItem::action(
                tr!("app.menu.install_cresoedit_command"),
                crate::shell_command::InstallShellCommand,
            ),
            MenuItem::action(
                tr!("app.menu.uninstall_cresoedit_command"),
                crate::shell_command::UninstallShellCommand,
            ),
            MenuItem::separator(),
            MenuItem::os_submenu(tr!("app.menu.services"), SystemMenuType::Services),
            MenuItem::separator(),
        ]);
    }
    app_items.push(MenuItem::action(
        tr!("app.menu.quit", app_name = APP_NAME),
        Quit,
    ));
    vec![
        Menu::new(APP_NAME).items(app_items),
        Menu::new(tr!("app.shared.file")).items(vec![
            MenuItem::action(tr!("app.menu.new_file"), NewTab),
            MenuItem::action(tr!("app.menu.new_window"), NewWindow),
            MenuItem::separator(),
            MenuItem::action(tr!("app.menu.open_file"), OpenFile),
            MenuItem::action(tr!("app.menu.open_project_folder"), OpenFolder),
            MenuItem::action(
                tr!("app.menu.open_project_folder_in_new_window"),
                OpenFolderInNewWindow,
            ),
            MenuItem::action(
                tr!("app.menu.connect_to_ssh_host"),
                crate::actions::ConnectSshHost,
            ),
            MenuItem::action(tr!("app.menu.find_file_in_repository"), QuickOpen),
            MenuItem::action(tr!("app.menu.project_manager"), ToggleProjectManager),
            MenuItem::separator(),
            MenuItem::action(tr!("common.save"), SaveFile),
            MenuItem::action(tr!("app.menu.save_as"), SaveFileAs),
            MenuItem::separator(),
            MenuItem::action(tr!("app.menu.close_tab"), CloseTab),
            MenuItem::action(tr!("app.menu.reopen_closed_tab"), ReopenClosedTab),
            MenuItem::action(tr!("app.menu.close_window"), CloseWindow),
        ]),
        edit_menu(),
        Menu::new(tr!("app.menu.view")).items(vec![
            MenuItem::action(tr!("app.menu.toggle_sidebar"), ToggleSidebar),
            MenuItem::action(tr!("app.menu.switch_sidebar_side"), ToggleSidebarPosition),
            MenuItem::action(tr!("app.menu.toggle_ai_agent_dock"), ToggleAgentDock),
            MenuItem::action(
                tr!("app.menu.toggle_fullscreen_ai_workspace"),
                ToggleAgentFullscreen,
            ),
            MenuItem::action(
                tr!("app.menu.attach_selection_to_ai_agent"),
                AttachSelectionToAgent,
            ),
            MenuItem::action(tr!("app.menu.toggle_terminal"), ToggleTerminal),
            MenuItem::action(tr!("app.menu.toggle_split_view"), ToggleSplitEditor),
            MenuItem::action(tr!("app.menu.toggle_git_panel"), ToggleGitPanel),
            MenuItem::action(tr!("app.menu.toggle_outline"), ToggleOutlinePanel),
            MenuItem::action(tr!("app.menu.git_branches"), OpenBranchSwitcher),
            MenuItem::separator(),
            MenuItem::action(tr!("app.menu.zoom_in"), ZoomIn),
            MenuItem::action(tr!("app.menu.zoom_out"), ZoomOut),
            MenuItem::action(tr!("app.menu.actual_size_100"), ZoomReset),
            MenuItem::separator(),
            MenuItem::action(tr!("app.menu.toggle_soft_wrap"), ToggleSoftWrap),
            MenuItem::action(tr!("app.menu.toggle_show_whitespace"), ToggleShowWhitespace),
            MenuItem::action(tr!("app.menu.toggle_minimap"), ToggleMinimap),
            MenuItem::action(tr!("app.menu.toggle_autosave"), ToggleAutosave),
            MenuItem::action(tr!("app.menu.color_theme"), crate::actions::OpenThemePicker),
            MenuItem::action(tr!("app.menu.switch_light_dark_theme"), ToggleTheme),
            MenuItem::separator(),
            MenuItem::action(tr!("app.menu.toggle_full_screen"), ToggleFullscreen),
        ]),
        Menu::new(tr!("app.menu.window")).items(vec![
            MenuItem::action(tr!("app.shared.minimize"), MinimizeWindow),
            MenuItem::action(tr!("app.menu.zoom"), ZoomWindow),
            MenuItem::separator(),
            MenuItem::action(tr!("app.menu.toggle_full_screen"), ToggleFullscreen),
        ]),
        Menu::new(tr!("app.menu.help")).items(vec![
            MenuItem::action(tr!("app.menu.run_setup_again"), RunSetupWizard),
            MenuItem::action(tr!("app.menu.report_a_bug"), ReportBug),
        ]),
    ]
}

/// Registers the native macOS Dock right-click menu (`applicationDockMenu:`) so users can
/// open additional editor windows directly from the Dock icon.
pub(crate) fn install_dock_menu(cx: &App) {
    cx.set_dock_menu(vec![
        MenuItem::action(tr!("app.menu.new_window"), NewWindow),
        MenuItem::action(tr!("app.menu.open_project_folder"), OpenFolderInNewWindow),
    ]);
}

/// The Edit menu: undo, clipboard, multi-cursor, line, and search commands.
fn edit_menu() -> Menu {
    Menu::new(tr!("common.edit")).items(vec![
        MenuItem::os_action(tr!("common.undo"), Undo, OsAction::Undo),
        MenuItem::os_action(tr!("common.redo"), Redo, OsAction::Redo),
        MenuItem::separator(),
        MenuItem::os_action(tr!("common.cut"), Cut, OsAction::Cut),
        MenuItem::os_action(tr!("common.copy"), Copy, OsAction::Copy),
        MenuItem::os_action(tr!("common.paste"), Paste, OsAction::Paste),
        MenuItem::os_action(tr!("app.menu.select_all"), SelectAll, OsAction::SelectAll),
        MenuItem::separator(),
        MenuItem::action(tr!("app.menu.select_next_occurrence"), SelectNextOccurrence),
        MenuItem::action(tr!("app.menu.select_all_occurrences"), SelectAllOccurrences),
        MenuItem::action(tr!("app.menu.add_cursor_above"), AddCursorAbove),
        MenuItem::action(tr!("app.menu.add_cursor_below"), AddCursorBelow),
        MenuItem::separator(),
        MenuItem::action(tr!("app.menu.move_line_up"), MoveLineUp),
        MenuItem::action(tr!("app.menu.move_line_down"), MoveLineDown),
        MenuItem::action(tr!("app.menu.duplicate_line_up"), DuplicateLineUp),
        MenuItem::action(tr!("app.menu.duplicate_line_down"), DuplicateLineDown),
        MenuItem::action(tr!("app.menu.toggle_line_comment"), ToggleLineComment),
        MenuItem::action(tr!("app.menu.format_document"), FormatDocument),
        MenuItem::action(tr!("app.menu.edit_with_agent"), EditWithAgent),
        MenuItem::separator(),
        MenuItem::action(tr!("app.menu.find_in_file"), Search),
        MenuItem::action(tr!("app.menu.find_in_project"), FocusProjectSearch),
        MenuItem::separator(),
        MenuItem::action(tr!("app.menu.go_back"), GoBack),
        MenuItem::action(tr!("app.menu.go_forward"), GoForward),
    ])
}

#[cfg(test)]
mod tests {
    use creso_kit::{Menu, MenuItem, SystemMenuType};

    use super::{app_menus, compact_menu_items};
    use crate::actions::{OpenSettings, Quit};

    /// A short description of each item: `>Name` for a submenu, `-` for a separator.
    fn outline(items: &[MenuItem]) -> Vec<String> {
        items
            .iter()
            .map(|item| match item {
                MenuItem::Separator => String::from("-"),
                MenuItem::Submenu(menu) => format!(">{}", menu.name),
                MenuItem::SystemMenu(menu) => format!("system:{}", menu.name),
                MenuItem::Action { name, .. } => name.to_string(),
            })
            .collect()
    }

    #[test]
    fn the_compact_menu_lists_the_menus_then_the_application_entries() {
        let menus = vec![
            Menu::new("App").items(vec![
                MenuItem::action("Settings…", OpenSettings),
                MenuItem::separator(),
                MenuItem::os_submenu("Services", SystemMenuType::Services),
                MenuItem::separator(),
                MenuItem::action("Quit", Quit),
            ]),
            Menu::new("File").items(vec![MenuItem::action("Quit too", Quit)]),
            Menu::new("Edit"),
        ];
        assert_eq!(
            outline(&compact_menu_items(menus)),
            [">File", ">Edit", "Settings…", "-", "Quit"]
        );
        assert_eq!(
            outline(&compact_menu_items(Vec::new())),
            Vec::<String>::new()
        );
    }

    #[test]
    fn every_menu_of_the_app_is_reachable_from_the_compact_menu() {
        let menus = app_menus();
        let names: Vec<String> = menus
            .iter()
            .skip(1)
            .map(|menu| format!(">{}", menu.name))
            .collect();
        assert_eq!(names, [">File", ">Edit", ">View", ">Window", ">Help"]);
        let compact = outline(&compact_menu_items(app_menus()));
        assert_eq!(compact.get(..names.len()), Some(names.as_slice()));
        assert!(compact.iter().any(|item| item == "Settings…"));
        assert!(compact.last().is_some_and(|item| item.starts_with("Quit ")));
        assert!(!compact.iter().any(|item| item.starts_with("system:")));
        // Submenus keep all their entries.
        for (menu, item) in menus.iter().skip(1).zip(compact_menu_items(app_menus())) {
            let MenuItem::Submenu(submenu) = item else {
                continue;
            };
            assert_eq!(outline(&submenu.items), outline(&menu.items));
        }
        let help_items = menus
            .iter()
            .find(|menu| menu.name == "Help")
            .map_or_default(|menu| outline(&menu.items));
        assert!(help_items.iter().any(|item| item == "Run Setup Again"));
    }
}
