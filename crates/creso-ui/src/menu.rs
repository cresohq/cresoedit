//! The application menus (`CresoEdit`, `File`, `Edit`, `View`, `Window`, `Help`): the native menu
//! bar on macOS and the menu of the in-window menu button on Linux and Windows.

use creso_core::APP_NAME;
use gpui_kit::base::input::{AddCursorAbove, AddCursorBelow};
use gpui_kit::component::input::{Copy, Cut, Paste, Redo, Search, SelectAll, Undo};
use gpui_kit::component::native_menu::NativeMenu;
use gpui_kit::{App, Menu, MenuItem, OsAction, SystemMenuType};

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
        MenuItem::action("Settings…", OpenSettings),
        MenuItem::action("Check for Updates…", crate::updater::CheckForUpdates),
        MenuItem::separator(),
    ];
    if cfg!(target_os = "macos") {
        app_items.extend([
            MenuItem::action(
                "Install \"cresoedit\" Command…",
                crate::shell_command::InstallShellCommand,
            ),
            MenuItem::action(
                "Uninstall \"cresoedit\" Command…",
                crate::shell_command::UninstallShellCommand,
            ),
            MenuItem::separator(),
            MenuItem::os_submenu("Services", SystemMenuType::Services),
            MenuItem::separator(),
        ]);
    }
    app_items.push(MenuItem::action(format!("Quit {APP_NAME}"), Quit));
    vec![
        Menu::new(APP_NAME).items(app_items),
        Menu::new("File").items(vec![
            MenuItem::action("New File", NewTab),
            MenuItem::action("New Window", NewWindow),
            MenuItem::separator(),
            MenuItem::action("Open File…", OpenFile),
            MenuItem::action("Open Project Folder…", OpenFolder),
            MenuItem::action("Open Project Folder in New Window…", OpenFolderInNewWindow),
            MenuItem::action("Connect to SSH Host…", crate::actions::ConnectSshHost),
            MenuItem::action("Find File in Repository…", QuickOpen),
            MenuItem::action("Project Manager…", ToggleProjectManager),
            MenuItem::separator(),
            MenuItem::action("Save", SaveFile),
            MenuItem::action("Save As…", SaveFileAs),
            MenuItem::separator(),
            MenuItem::action("Close Tab", CloseTab),
            MenuItem::action("Reopen Closed Tab", ReopenClosedTab),
            MenuItem::action("Close Window", CloseWindow),
        ]),
        edit_menu(),
        Menu::new("View").items(vec![
            MenuItem::action("Toggle Sidebar", ToggleSidebar),
            MenuItem::action("Switch Sidebar Side", ToggleSidebarPosition),
            MenuItem::action("Toggle AI Agent Dock", ToggleAgentDock),
            MenuItem::action("Toggle Fullscreen AI Workspace", ToggleAgentFullscreen),
            MenuItem::action("Attach Selection to AI Agent", AttachSelectionToAgent),
            MenuItem::action("Toggle Terminal", ToggleTerminal),
            MenuItem::action("Toggle Split View", ToggleSplitEditor),
            MenuItem::action("Toggle Git Panel", ToggleGitPanel),
            MenuItem::action("Toggle Outline", ToggleOutlinePanel),
            MenuItem::action("Git Branches…", OpenBranchSwitcher),
            MenuItem::separator(),
            MenuItem::action("Zoom In", ZoomIn),
            MenuItem::action("Zoom Out", ZoomOut),
            MenuItem::action("Actual Size (100%)", ZoomReset),
            MenuItem::separator(),
            MenuItem::action("Toggle Soft Wrap", ToggleSoftWrap),
            MenuItem::action("Toggle Show Whitespace", ToggleShowWhitespace),
            MenuItem::action("Toggle Minimap", ToggleMinimap),
            MenuItem::action("Toggle Autosave", ToggleAutosave),
            MenuItem::action("Color Theme…", crate::actions::OpenThemePicker),
            MenuItem::action("Switch Light/Dark Theme", ToggleTheme),
            MenuItem::separator(),
            MenuItem::action("Toggle Full Screen", ToggleFullscreen),
        ]),
        Menu::new("Window").items(vec![
            MenuItem::action("Minimize", MinimizeWindow),
            MenuItem::action("Zoom", ZoomWindow),
            MenuItem::separator(),
            MenuItem::action("Toggle Full Screen", ToggleFullscreen),
        ]),
        Menu::new("Help").items(vec![
            MenuItem::action("Run Setup Again", RunSetupWizard),
            MenuItem::action("Report a Bug…", ReportBug),
        ]),
    ]
}

/// Registers the native macOS Dock right-click menu (`applicationDockMenu:`) so users can
/// open additional editor windows directly from the Dock icon.
pub(crate) fn install_dock_menu(cx: &App) {
    cx.set_dock_menu(vec![
        MenuItem::action("New Window", NewWindow),
        MenuItem::action("Open Project Folder…", OpenFolderInNewWindow),
    ]);
}

/// The Edit menu: undo, clipboard, multi-cursor, line, and search commands.
fn edit_menu() -> Menu {
    Menu::new("Edit").items(vec![
        MenuItem::os_action("Undo", Undo, OsAction::Undo),
        MenuItem::os_action("Redo", Redo, OsAction::Redo),
        MenuItem::separator(),
        MenuItem::os_action("Cut", Cut, OsAction::Cut),
        MenuItem::os_action("Copy", Copy, OsAction::Copy),
        MenuItem::os_action("Paste", Paste, OsAction::Paste),
        MenuItem::os_action("Select All", SelectAll, OsAction::SelectAll),
        MenuItem::separator(),
        MenuItem::action("Select Next Occurrence", SelectNextOccurrence),
        MenuItem::action("Select All Occurrences", SelectAllOccurrences),
        MenuItem::action("Add Cursor Above", AddCursorAbove),
        MenuItem::action("Add Cursor Below", AddCursorBelow),
        MenuItem::separator(),
        MenuItem::action("Move Line Up", MoveLineUp),
        MenuItem::action("Move Line Down", MoveLineDown),
        MenuItem::action("Duplicate Line Up", DuplicateLineUp),
        MenuItem::action("Duplicate Line Down", DuplicateLineDown),
        MenuItem::action("Toggle Line Comment", ToggleLineComment),
        MenuItem::action("Format Document", FormatDocument),
        MenuItem::action("Edit with Agent…", EditWithAgent),
        MenuItem::separator(),
        MenuItem::action("Find in File…", Search),
        MenuItem::action("Find in Project…", FocusProjectSearch),
        MenuItem::separator(),
        MenuItem::action("Go Back", GoBack),
        MenuItem::action("Go Forward", GoForward),
    ])
}

#[cfg(test)]
mod tests {
    use gpui_kit::{Menu, MenuItem, SystemMenuType};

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
