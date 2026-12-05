//! Native macOS application menu bar (`CresoEdit`, `File`, `Edit`, `View`, `Window`).

use creso_core::APP_NAME;
use gpui_kit::base::input::{AddCursorAbove, AddCursorBelow};
use gpui_kit::component::input::{Copy, Cut, Paste, Redo, Search, SelectAll, Undo};
use gpui_kit::{App, Menu, MenuItem, OsAction, SystemMenuType};

use crate::actions::{
    AttachSelectionToAgent, CloseTab, CloseWindow, DuplicateLineDown, DuplicateLineUp,
    FocusProjectSearch, FormatDocument, MinimizeWindow, MoveLineDown, MoveLineUp, NewTab,
    NewWindow, OpenBranchSwitcher, OpenFile, OpenFolder, OpenFolderInNewWindow, OpenSettings,
    QuickOpen, Quit, ReopenClosedTab, ReportBug, SaveFile, SaveFileAs, SelectAllOccurrences,
    SelectNextOccurrence, ToggleAgentDock, ToggleAgentFullscreen, ToggleAutosave, ToggleFullscreen,
    ToggleGitPanel, ToggleLineComment, ToggleMinimap, ToggleOutlinePanel, ToggleProjectManager,
    ToggleShowWhitespace, ToggleSidebar, ToggleSidebarPosition, ToggleSoftWrap, ToggleSplitEditor,
    ToggleTerminal, ToggleTheme, ZoomIn, ZoomOut, ZoomReset, ZoomWindow,
};

/// Registers the native OS menu bar so macOS Settings (`⌘,`), Edit OS actions,
/// View toggles, and Window/Fullscreen controls appear in the native top bar.
pub(crate) fn install_app_menus(cx: &App) {
    let mut app_items = vec![MenuItem::action("Settings…", OpenSettings)];
    #[cfg(target_os = "macos")]
    app_items.push(MenuItem::action(
        "Check for Updates…",
        crate::updater::CheckForUpdates,
    ));
    app_items.extend([
        MenuItem::separator(),
        MenuItem::os_submenu("Services", SystemMenuType::Services),
        MenuItem::separator(),
        MenuItem::action(format!("Quit {APP_NAME}"), Quit),
    ]);
    cx.set_menus(vec![
        Menu::new(APP_NAME).items(app_items),
        Menu::new("File").items(vec![
            MenuItem::action("New File", NewTab),
            MenuItem::action("New Window", NewWindow),
            MenuItem::separator(),
            MenuItem::action("Open File…", OpenFile),
            MenuItem::action("Open Project Folder…", OpenFolder),
            MenuItem::action("Open Project Folder in New Window…", OpenFolderInNewWindow),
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
            MenuItem::separator(),
            MenuItem::action("Find in File…", Search),
            MenuItem::action("Find in Project…", FocusProjectSearch),
        ]),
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
        Menu::new("Help").items(vec![MenuItem::action("Report a Bug…", ReportBug)]),
    ]);
}

/// Registers the native macOS Dock right-click menu (`applicationDockMenu:`) so users can
/// open additional editor windows directly from the Dock icon.
pub(crate) fn install_dock_menu(cx: &App) {
    cx.set_dock_menu(vec![
        MenuItem::action("New Window", NewWindow),
        MenuItem::action("Open Project Folder…", OpenFolderInNewWindow),
    ]);
}
