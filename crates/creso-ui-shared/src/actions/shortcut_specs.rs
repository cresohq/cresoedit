//! Ordered catalog of user-configurable keyboard shortcuts (Settings → Keybindings).

use creso_core::AppConfig;
use gpui_kit::Action;
// The component binds these but does not re-export them from `component::input`.
use gpui_kit::base::input::{
    AddCursorAbove, AddCursorBelow, DeleteToEndOfLine, MoveDown, MoveEnd, MoveHome, MoveLeft,
    MovePageDown, MovePageUp, MoveRight, MoveToEnd, MoveToNextWord, MoveToPreviousWord,
    MoveToStart, MoveUp,
};
use gpui_kit::component::input::{GoToDefinition, Search, ShowCompletions};

use super::{
    AttachSelectionToAgent, CURSOR_MOVEMENT, CloseTab, CloseWindow, DuplicateLineDown,
    DuplicateLineUp, EDITOR_CONTEXT, EditColorAtCursor, EditWithAgent, FindInTerminal,
    FocusOtherPane, FocusProjectSearch, FoldAll, FoldAtCursor, FormatDocument, GoBack, GoForward,
    MoveLineDown, MoveLineUp, NewTab, NewWindow, NextTab, OpenBranchSwitcher, OpenCommandSearch,
    OpenCresoPilot, OpenFile, OpenFolder, OpenSettings, OpenThemePicker, PrevTab, QuickOpen,
    RefreshExplorer, ReopenClosedTab, RunTask, SIDEBAR_TREE_CONTEXT, SaveFile, SaveFileAs,
    SelectAllOccurrences, SelectNextOccurrence, SidebarCopySelected, SidebarDeleteSelected,
    SidebarDuplicateSelected, SidebarPasteFiles, SidebarRenameSelected, SteerAgentPrompt,
    TERMINAL_CONTEXT, TERMINAL_FIND_CONTEXT, ToggleAgentDock, ToggleAgentFullscreen,
    ToggleAutosave, ToggleGitPanel, ToggleLineComment, ToggleMinimap, ToggleOutlinePanel,
    ToggleProjectManager, ToggleShowWhitespace, ToggleSidebar, ToggleSidebarPosition,
    ToggleSoftWrap, ToggleSplitEditor, ToggleTerminal, ToggleTheme, UnfoldAll, UnfoldAtCursor,
    ZoomIn, ZoomOut, ZoomReset,
};

/// Metadata and default keys for one user-customizable shortcut.
#[derive(Clone, Copy, Debug)]
pub struct ShortcutSpec {
    pub id: &'static str,
    pub category: &'static str,
    pub label: &'static str,
    /// Default keys under the macOS layout (Cmd, or Super on Linux), written with `secondary-`.
    /// The first one is shown in menus and tooltips. See [`super::default_keys`] for Linux Ctrl.
    pub default_keys: &'static [&'static str],
    pub contexts: &'static [Option<&'static str>],
    pub build_action: fn() -> Box<dyn Action>,
}

impl ShortcutSpec {
    /// Whether the action exists with `config`: Settings → Keyboard Shortcuts lists only these.
    pub fn is_available(&self, config: &AppConfig) -> bool {
        self.id != "toggle_outline_panel" || config.outline_sidebar
    }
}

const CTX_GLOBAL: &[Option<&str>] = &[None];
const CTX_GLOBAL_AND_EDITOR: &[Option<&str>] = &[None, Some(EDITOR_CONTEXT)];
const CTX_GLOBAL_EDITOR_AND_TERMINAL: &[Option<&str>] =
    &[None, Some(EDITOR_CONTEXT), Some(TERMINAL_CONTEXT)];
const CTX_EDITOR: &[Option<&str>] = &[Some(EDITOR_CONTEXT)];
/// The terminal and its find bar. The bar's field is named too, so the key wins there over
/// shortcuts bound in every `Input` (Find in Project with the Linux Ctrl shortcuts).
const CTX_TERMINAL: &[Option<&str>] = &[
    Some(TERMINAL_CONTEXT),
    Some(TERMINAL_FIND_CONTEXT),
    Some("TerminalFind > Input"),
];
/// Code editors only, not single-line inputs that share the `Input` context.
const CTX_EDITOR_MODE: &[Option<&str>] = &[Some("Input && mode == editor")];
const CTX_SIDEBAR: &[Option<&str>] = &[Some(SIDEBAR_TREE_CONTEXT)];
/// The message box of the agent panel.
const CTX_AGENT_COMPOSER: &[Option<&str>] = &[Some("AgentComposer > Input")];

/// A cursor movement action in text inputs. Its default keys (see [`super::defaults`]) are the
/// ones the input component binds, so the Mac layout's are written here.
const fn motion(
    id: &'static str,
    label: &'static str,
    default_keys: &'static [&'static str],
    build_action: fn() -> Box<dyn Action>,
) -> ShortcutSpec {
    ShortcutSpec {
        id,
        category: CURSOR_MOVEMENT,
        label,
        default_keys,
        contexts: CTX_EDITOR,
        build_action,
    }
}

/// An editor command bound in text editors.
const fn editor_spec(
    id: &'static str,
    label: &'static str,
    default_keys: &'static [&'static str],
    build_action: fn() -> Box<dyn Action>,
) -> ShortcutSpec {
    ShortcutSpec {
        id,
        category: "Editor",
        label,
        default_keys,
        contexts: CTX_EDITOR,
        build_action,
    }
}

/// [`motion`] with the action's type.
macro_rules! motion {
    ($id:literal, $label:literal, $keys:expr, $action:ident) => {
        motion($id, $label, $keys, || Box::new($action))
    };
}

/// An editor command without a default key.
macro_rules! unbound {
    ($id:literal, $label:literal, $action:ident) => {
        editor_spec($id, $label, &[], || Box::new(super::$action))
    };
}

const LINE_START: &[&str] = &["secondary-left", "home", "ctrl-a"];
const LINE_END: &[&str] = &["secondary-right", "end", "ctrl-e"];
const DELETE_EOL: &[&str] = &["secondary-delete"];

/// Ordered catalog of all user-configurable keyboard shortcuts shown in Settings → Shortcuts.
pub const SHORTCUT_SPECS: &[ShortcutSpec] = &[
    // Navigation
    ShortcutSpec {
        id: "quick_open",
        category: "Navigation",
        label: "Quick Open / Switch Tab",
        default_keys: &["secondary-t", "secondary-p"],
        contexts: CTX_GLOBAL,
        build_action: || Box::new(QuickOpen),
    },
    ShortcutSpec {
        id: "command_search",
        category: "Navigation",
        label: "Command Search",
        default_keys: &[],
        contexts: CTX_GLOBAL,
        build_action: || Box::new(OpenCommandSearch),
    },
    ShortcutSpec {
        id: "go_back",
        category: "Navigation",
        label: "Go Back",
        default_keys: &["ctrl--"],
        contexts: CTX_GLOBAL,
        build_action: || Box::new(GoBack),
    },
    ShortcutSpec {
        id: "go_forward",
        category: "Navigation",
        label: "Go Forward",
        default_keys: &["ctrl-shift--"],
        contexts: CTX_GLOBAL,
        build_action: || Box::new(GoForward),
    },
    ShortcutSpec {
        id: "focus_project_search",
        category: "Navigation",
        label: "Find in Project",
        default_keys: &["secondary-shift-f"],
        contexts: CTX_GLOBAL_AND_EDITOR,
        build_action: || Box::new(FocusProjectSearch),
    },
    ShortcutSpec {
        id: "toggle_project_manager",
        category: "Navigation",
        label: "Projects Sidebar",
        default_keys: &["secondary-shift-p"],
        contexts: CTX_GLOBAL,
        build_action: || Box::new(ToggleProjectManager),
    },
    ShortcutSpec {
        id: "toggle_git_panel",
        category: "Navigation",
        label: "Git: Toggle Sidebar",
        default_keys: &["secondary-shift-g"],
        contexts: CTX_GLOBAL,
        build_action: || Box::new(ToggleGitPanel),
    },
    ShortcutSpec {
        id: "toggle_outline_panel",
        category: "Navigation",
        label: "Outline: Toggle Sidebar",
        default_keys: &["secondary-shift-e"],
        contexts: CTX_GLOBAL,
        build_action: || Box::new(ToggleOutlinePanel),
    },
    ShortcutSpec {
        id: "show_problems",
        category: "Navigation",
        label: "Problems: Show",
        default_keys: &[],
        contexts: CTX_GLOBAL,
        build_action: || Box::new(super::ShowProblems),
    },
    ShortcutSpec {
        id: "open_branch_switcher",
        category: "Navigation",
        label: "Git: Switch Branch",
        default_keys: &["secondary-shift-b"],
        contexts: CTX_GLOBAL,
        build_action: || Box::new(OpenBranchSwitcher),
    },
    ShortcutSpec {
        id: "open_settings",
        category: "Navigation",
        label: "Open Settings",
        default_keys: &["secondary-,"],
        contexts: CTX_GLOBAL,
        build_action: || Box::new(OpenSettings),
    },
    ShortcutSpec {
        id: "open_theme_picker",
        category: "Navigation",
        label: "Color Theme Picker",
        default_keys: &["secondary-shift-k"],
        contexts: CTX_GLOBAL,
        build_action: || Box::new(OpenThemePicker),
    },
    ShortcutSpec {
        id: "toggle_theme",
        category: "Navigation",
        label: "Toggle Light / Dark Theme",
        default_keys: &["secondary-shift-t"],
        contexts: CTX_GLOBAL,
        build_action: || Box::new(ToggleTheme),
    },
    // Files & Tabs
    ShortcutSpec {
        id: "new_window",
        category: "Files & Tabs",
        label: "New Window",
        default_keys: &["secondary-shift-n"],
        contexts: CTX_GLOBAL,
        build_action: || Box::new(NewWindow),
    },
    ShortcutSpec {
        id: "new_tab",
        category: "Files & Tabs",
        label: "New File",
        default_keys: &["secondary-n"],
        contexts: CTX_GLOBAL,
        build_action: || Box::new(NewTab),
    },
    ShortcutSpec {
        id: "open_file",
        category: "Files & Tabs",
        label: "Open File",
        default_keys: &["secondary-o"],
        contexts: CTX_GLOBAL,
        build_action: || Box::new(OpenFile),
    },
    ShortcutSpec {
        id: "open_folder",
        category: "Files & Tabs",
        label: "Open Project Folder",
        default_keys: &["secondary-shift-o"],
        contexts: CTX_GLOBAL,
        build_action: || Box::new(OpenFolder),
    },
    ShortcutSpec {
        id: "connect_ssh_host",
        category: "Files & Tabs",
        label: "Connect to SSH Host",
        default_keys: &[],
        contexts: CTX_GLOBAL,
        build_action: || Box::new(super::ConnectSshHost),
    },
    ShortcutSpec {
        id: "save_file",
        category: "Files & Tabs",
        label: "Save File",
        default_keys: &["secondary-s"],
        contexts: CTX_GLOBAL,
        build_action: || Box::new(SaveFile),
    },
    ShortcutSpec {
        id: "save_file_as",
        category: "Files & Tabs",
        label: "Save File As",
        default_keys: &["secondary-shift-s"],
        contexts: CTX_GLOBAL,
        build_action: || Box::new(SaveFileAs),
    },
    ShortcutSpec {
        id: "close_tab",
        category: "Files & Tabs",
        label: "Close Tab",
        default_keys: &["secondary-w"],
        contexts: CTX_GLOBAL,
        build_action: || Box::new(CloseTab),
    },
    ShortcutSpec {
        id: "reopen_closed_tab",
        category: "Files & Tabs",
        label: "Reopen Closed Tab",
        default_keys: &["secondary-shift-w"],
        contexts: CTX_GLOBAL,
        build_action: || Box::new(ReopenClosedTab),
    },
    ShortcutSpec {
        id: "close_window",
        category: "Files & Tabs",
        label: "Close Window",
        default_keys: &["secondary-alt-w"],
        contexts: CTX_GLOBAL,
        build_action: || Box::new(CloseWindow),
    },
    ShortcutSpec {
        id: "next_tab",
        category: "Files & Tabs",
        label: "Next Tab",
        default_keys: &["ctrl-tab", "secondary-alt-right"],
        contexts: CTX_GLOBAL,
        build_action: || Box::new(NextTab),
    },
    ShortcutSpec {
        id: "prev_tab",
        category: "Files & Tabs",
        label: "Previous Tab",
        default_keys: &["ctrl-shift-tab", "secondary-alt-left"],
        contexts: CTX_GLOBAL,
        build_action: || Box::new(PrevTab),
    },
    // Editor
    ShortcutSpec {
        id: "select_next_occurrence",
        category: "Editor",
        label: "Select Next Occurrence",
        default_keys: &["secondary-d"],
        contexts: CTX_EDITOR_MODE,
        build_action: || Box::new(SelectNextOccurrence),
    },
    ShortcutSpec {
        id: "select_all_occurrences",
        category: "Editor",
        label: "Select All Occurrences",
        default_keys: &["secondary-ctrl-g"],
        contexts: CTX_EDITOR_MODE,
        build_action: || Box::new(SelectAllOccurrences),
    },
    editor_spec(
        "add_cursor_above",
        "Add Cursor Above",
        &["secondary-alt-up"],
        || Box::new(AddCursorAbove),
    ),
    editor_spec(
        "add_cursor_below",
        "Add Cursor Below",
        &["secondary-alt-down"],
        || Box::new(AddCursorBelow),
    ),
    ShortcutSpec {
        id: "edit_with_agent",
        category: "Editor",
        label: "Edit with Agent",
        default_keys: &["secondary-shift-i"],
        contexts: CTX_GLOBAL_AND_EDITOR,
        build_action: || Box::new(EditWithAgent),
    },
    editor_spec(
        "format_document",
        "Format Document",
        &["alt-shift-f"],
        || Box::new(FormatDocument),
    ),
    ShortcutSpec {
        id: "fold",
        category: "Editor",
        label: "Fold",
        default_keys: &["alt-secondary-["],
        contexts: CTX_EDITOR_MODE,
        build_action: || Box::new(FoldAtCursor),
    },
    ShortcutSpec {
        id: "unfold",
        category: "Editor",
        label: "Unfold",
        default_keys: &["alt-secondary-]"],
        contexts: CTX_EDITOR_MODE,
        build_action: || Box::new(UnfoldAtCursor),
    },
    ShortcutSpec {
        id: "fold_all",
        category: "Editor",
        label: "Fold All",
        default_keys: &["secondary-k secondary-0"],
        contexts: CTX_EDITOR_MODE,
        build_action: || Box::new(FoldAll),
    },
    ShortcutSpec {
        id: "unfold_all",
        category: "Editor",
        label: "Unfold All",
        default_keys: &["secondary-k secondary-j"],
        contexts: CTX_EDITOR_MODE,
        build_action: || Box::new(UnfoldAll),
    },
    editor_spec(
        "toggle_line_comment",
        "Toggle Line Comment",
        &["secondary-/", "secondary-shift-/", "secondary-shift-7"],
        || Box::new(ToggleLineComment),
    ),
    editor_spec("go_to_definition", "Go to Definition", &["f12"], || {
        Box::new(GoToDefinition)
    }),
    editor_spec("find_references", "Find References", &["shift-f12"], || {
        Box::new(super::FindReferences)
    }),
    editor_spec("rename_symbol", "Rename Symbol", &["f2"], || {
        Box::new(super::RenameSymbol)
    }),
    unbound! { "next_conflict", "Next Conflict", NextConflict },
    unbound! { "previous_conflict", "Previous Conflict", PreviousConflict },
    unbound! { "accept_current", "Accept Current", AcceptCurrentConflictSide },
    unbound! { "accept_incoming", "Accept Incoming", AcceptIncomingConflictSide },
    unbound! { "accept_both", "Accept Both", AcceptBothConflictSides },
    unbound! { "resolve_conflict", "Resolve Conflict with Agent", ResolveConflictWithAgent },
    unbound! { "resolve_all_conflicts", "Resolve All Conflicts with Agent", ResolveAllConflictsWithAgent },
    editor_spec(
        "edit_color_at_cursor",
        "Edit Color Under Cursor",
        &["secondary-shift-c"],
        || Box::new(EditColorAtCursor),
    ),
    editor_spec(
        "show_completions",
        "Trigger Suggest",
        &["ctrl-space"],
        || Box::new(ShowCompletions),
    ),
    ShortcutSpec {
        id: "find_in_file",
        category: "Editor",
        label: "Find in File",
        default_keys: &["secondary-f"],
        contexts: CTX_GLOBAL,
        build_action: || Box::new(Search),
    },
    editor_spec("move_line_up", "Move Line Up", &["alt-up"], || {
        Box::new(MoveLineUp)
    }),
    editor_spec("move_line_down", "Move Line Down", &["alt-down"], || {
        Box::new(MoveLineDown)
    }),
    editor_spec(
        "duplicate_line_up",
        "Duplicate Line Up",
        &["alt-shift-up"],
        || Box::new(DuplicateLineUp),
    ),
    editor_spec(
        "duplicate_line_down",
        "Duplicate Line Down",
        &["alt-shift-down"],
        || Box::new(DuplicateLineDown),
    ),
    ShortcutSpec {
        id: "toggle_soft_wrap",
        category: "Editor",
        label: "Toggle Soft Wrap",
        default_keys: &["alt-z"],
        contexts: CTX_GLOBAL,
        build_action: || Box::new(ToggleSoftWrap),
    },
    ShortcutSpec {
        id: "toggle_show_whitespace",
        category: "Editor",
        label: "Toggle Show Whitespace",
        default_keys: &[],
        contexts: CTX_GLOBAL,
        build_action: || Box::new(ToggleShowWhitespace),
    },
    ShortcutSpec {
        id: "toggle_minimap",
        category: "Editor",
        label: "Toggle Minimap",
        default_keys: &[],
        contexts: CTX_GLOBAL,
        build_action: || Box::new(ToggleMinimap),
    },
    ShortcutSpec {
        id: "toggle_autosave",
        category: "Editor",
        label: "Toggle Autosave",
        default_keys: &[],
        contexts: CTX_GLOBAL,
        build_action: || Box::new(ToggleAutosave),
    },
    // View & Panels
    ShortcutSpec {
        id: "toggle_sidebar",
        category: "View & Panels",
        label: "Toggle Sidebar",
        default_keys: &["secondary-b"],
        contexts: CTX_GLOBAL,
        build_action: || Box::new(ToggleSidebar),
    },
    ShortcutSpec {
        id: "toggle_sidebar_position",
        category: "View & Panels",
        label: "Switch Sidebar Side",
        default_keys: &[],
        contexts: CTX_GLOBAL,
        build_action: || Box::new(ToggleSidebarPosition),
    },
    ShortcutSpec {
        id: "toggle_agent_dock",
        category: "View & Panels",
        label: "Toggle AI Agent Dock",
        default_keys: &["secondary-l"],
        contexts: CTX_GLOBAL,
        build_action: || Box::new(ToggleAgentDock),
    },
    ShortcutSpec {
        id: "toggle_agent_fullscreen",
        category: "View & Panels",
        label: "Toggle Fullscreen AI Workspace",
        default_keys: &["secondary-i"],
        contexts: CTX_GLOBAL,
        build_action: || Box::new(ToggleAgentFullscreen),
    },
    ShortcutSpec {
        id: "open_creso_pilot",
        category: "View & Panels",
        label: "Open Creso Pilot",
        default_keys: &["secondary-alt-p"],
        contexts: CTX_GLOBAL,
        build_action: || Box::new(OpenCresoPilot),
    },
    ShortcutSpec {
        id: "attach_selection_to_agent",
        category: "View & Panels",
        label: "Attach File / Selection to AI Agent",
        default_keys: &["secondary-shift-l"],
        contexts: CTX_GLOBAL_EDITOR_AND_TERMINAL,
        build_action: || Box::new(AttachSelectionToAgent),
    },
    ShortcutSpec {
        id: "steer_agent_prompt",
        category: "View & Panels",
        label: "Steer Message into Running Agent Turn",
        default_keys: &["secondary-enter"],
        contexts: CTX_AGENT_COMPOSER,
        build_action: || Box::new(SteerAgentPrompt),
    },
    ShortcutSpec {
        id: "toggle_terminal",
        category: "View & Panels",
        label: "Toggle Terminal",
        default_keys: &["secondary-y"],
        contexts: CTX_GLOBAL,
        build_action: || Box::new(ToggleTerminal),
    },
    ShortcutSpec {
        id: "run_task",
        category: "View & Panels",
        label: "Run Task",
        default_keys: &["secondary-alt-r"],
        contexts: CTX_GLOBAL_EDITOR_AND_TERMINAL,
        build_action: || Box::new(RunTask),
    },
    ShortcutSpec {
        id: "find_in_terminal",
        category: "View & Panels",
        label: "Find in Terminal",
        default_keys: &["secondary-f"],
        contexts: CTX_TERMINAL,
        build_action: || Box::new(FindInTerminal),
    },
    ShortcutSpec {
        id: "toggle_split_editor",
        category: "View & Panels",
        label: "Toggle Split Editor",
        default_keys: &["secondary-\\"],
        contexts: CTX_GLOBAL,
        build_action: || Box::new(ToggleSplitEditor),
    },
    ShortcutSpec {
        id: "focus_other_pane",
        category: "View & Panels",
        label: "Focus Other Split Pane",
        default_keys: &[],
        contexts: CTX_GLOBAL,
        build_action: || Box::new(FocusOtherPane),
    },
    ShortcutSpec {
        id: "zoom_in",
        category: "View & Panels",
        label: "Zoom In",
        default_keys: &["secondary-+", "secondary-=", "secondary-shift-="],
        contexts: CTX_GLOBAL,
        build_action: || Box::new(ZoomIn),
    },
    ShortcutSpec {
        id: "zoom_out",
        category: "View & Panels",
        label: "Zoom Out",
        default_keys: &["secondary--"],
        contexts: CTX_GLOBAL,
        build_action: || Box::new(ZoomOut),
    },
    ShortcutSpec {
        id: "zoom_reset",
        category: "View & Panels",
        label: "Reset Zoom (100%)",
        default_keys: &["secondary-0"],
        contexts: CTX_GLOBAL,
        build_action: || Box::new(ZoomReset),
    },
    ShortcutSpec {
        id: "refresh_explorer",
        category: "View & Panels",
        label: "Refresh Explorer",
        default_keys: &["secondary-shift-r"],
        contexts: CTX_GLOBAL,
        build_action: || Box::new(RefreshExplorer),
    },
    // Sidebar Explorer
    ShortcutSpec {
        id: "sidebar_rename",
        category: "Sidebar Explorer",
        label: "Rename Selected",
        default_keys: &["enter"],
        contexts: CTX_SIDEBAR,
        build_action: || Box::new(SidebarRenameSelected),
    },
    ShortcutSpec {
        id: "sidebar_delete",
        category: "Sidebar Explorer",
        label: "Delete Selected",
        default_keys: &["secondary-backspace", "delete"],
        contexts: CTX_SIDEBAR,
        build_action: || Box::new(SidebarDeleteSelected),
    },
    ShortcutSpec {
        id: "sidebar_duplicate",
        category: "Sidebar Explorer",
        label: "Duplicate Selected",
        default_keys: &["secondary-d"],
        contexts: CTX_SIDEBAR,
        build_action: || Box::new(SidebarDuplicateSelected),
    },
    ShortcutSpec {
        id: "sidebar_copy",
        category: "Sidebar Explorer",
        label: "Copy Selected",
        default_keys: &["secondary-c"],
        contexts: CTX_SIDEBAR,
        build_action: || Box::new(SidebarCopySelected),
    },
    ShortcutSpec {
        id: "sidebar_paste",
        category: "Sidebar Explorer",
        label: "Paste Files",
        default_keys: &["secondary-v"],
        contexts: CTX_SIDEBAR,
        build_action: || Box::new(SidebarPasteFiles),
    },
    // Cursor Movement (braces keep rustfmt from spreading each entry over five lines)
    motion! { "move_left", "Move Left", &["left"], MoveLeft },
    motion! { "move_right", "Move Right", &["right"], MoveRight },
    motion! { "move_up", "Move Up", &["up"], MoveUp },
    motion! { "move_down", "Move Down", &["down"], MoveDown },
    motion! { "move_word_left", "Move to Previous Word", &["alt-left"], MoveToPreviousWord },
    motion! { "move_word_right", "Move to Next Word", &["alt-right"], MoveToNextWord },
    motion! { "move_line_start", "Move to Line Start", LINE_START, MoveHome },
    motion! { "move_line_end", "Move to Line End", LINE_END, MoveEnd },
    motion! { "move_buffer_start", "Move to Start of File", &["secondary-up"], MoveToStart },
    motion! { "move_buffer_end", "Move to End of File", &["secondary-down"], MoveToEnd },
    motion! { "page_up", "Page Up", &["pageup"], MovePageUp },
    motion! { "page_down", "Page Down", &["pagedown"], MovePageDown },
    motion! { "delete_to_end_of_line", "Delete to End of Line", DELETE_EOL, DeleteToEndOfLine },
];

#[cfg(test)]
mod tests {
    use super::SHORTCUT_SPECS;
    use creso_core::AppConfig;

    #[test]
    fn only_the_outline_shortcut_depends_on_the_outline_setting() {
        let on = AppConfig::default();
        let off = AppConfig {
            outline_sidebar: false,
            ..AppConfig::default()
        };
        assert!(SHORTCUT_SPECS.iter().all(|spec| spec.is_available(&on)));
        let hidden: Vec<_> = SHORTCUT_SPECS
            .iter()
            .filter(|spec| !spec.is_available(&off))
            .map(|spec| spec.id)
            .collect();
        assert_eq!(hidden, ["toggle_outline_panel"]);
    }
}
