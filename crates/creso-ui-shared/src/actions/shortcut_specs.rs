//! Ordered catalog of user-configurable keyboard shortcuts (Settings → Keybindings).

use creso_core::AppConfig;
use creso_i18n::Key;
use creso_kit::Action;
// The component binds these but does not re-export them from `component::input`.
use creso_kit::base::input::{
    AddCursorAbove, AddCursorBelow, DeleteToEndOfLine, MoveDown, MoveEnd, MoveHome, MoveLeft,
    MovePageDown, MovePageUp, MoveRight, MoveToEnd, MoveToNextWord, MoveToPreviousWord,
    MoveToStart, MoveUp,
};
use creso_kit::component::input::{GoToDefinition, Search, ShowCompletions};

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
    pub category: Key,
    pub label: Key,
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
    label: Key,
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
    label: Key,
    default_keys: &'static [&'static str],
    build_action: fn() -> Box<dyn Action>,
) -> ShortcutSpec {
    ShortcutSpec {
        id,
        category: tr_key!("shortcuts.category.editor"),
        label,
        default_keys,
        contexts: CTX_EDITOR,
        build_action,
    }
}

/// [`motion`] with the action's type.
macro_rules! motion {
    ($id:literal, $label:expr, $keys:expr, $action:ident) => {
        motion($id, $label, $keys, || Box::new($action))
    };
}

/// An editor command without a default key.
macro_rules! unbound {
    ($id:literal, $label:expr, $action:ident) => {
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
        category: tr_key!("shortcuts.category.navigation"),
        label: tr_key!("shortcuts.action.quick_open"),
        default_keys: &["secondary-t", "secondary-p"],
        contexts: CTX_GLOBAL,
        build_action: || Box::new(QuickOpen),
    },
    ShortcutSpec {
        id: "command_search",
        category: tr_key!("shortcuts.category.navigation"),
        label: tr_key!("shortcuts.action.command_search"),
        default_keys: &[],
        contexts: CTX_GLOBAL,
        build_action: || Box::new(OpenCommandSearch),
    },
    ShortcutSpec {
        id: "go_back",
        category: tr_key!("shortcuts.category.navigation"),
        label: tr_key!("shortcuts.action.go_back"),
        default_keys: &["ctrl--"],
        contexts: CTX_GLOBAL,
        build_action: || Box::new(GoBack),
    },
    ShortcutSpec {
        id: "go_forward",
        category: tr_key!("shortcuts.category.navigation"),
        label: tr_key!("shortcuts.action.go_forward"),
        default_keys: &["ctrl-shift--"],
        contexts: CTX_GLOBAL,
        build_action: || Box::new(GoForward),
    },
    ShortcutSpec {
        id: "focus_project_search",
        category: tr_key!("shortcuts.category.navigation"),
        label: tr_key!("shortcuts.action.focus_project_search"),
        default_keys: &["secondary-shift-f"],
        contexts: CTX_GLOBAL_AND_EDITOR,
        build_action: || Box::new(FocusProjectSearch),
    },
    ShortcutSpec {
        id: "toggle_project_manager",
        category: tr_key!("shortcuts.category.navigation"),
        label: tr_key!("shortcuts.action.toggle_project_manager"),
        default_keys: &["secondary-shift-p"],
        contexts: CTX_GLOBAL,
        build_action: || Box::new(ToggleProjectManager),
    },
    ShortcutSpec {
        id: "toggle_git_panel",
        category: tr_key!("shortcuts.category.navigation"),
        label: tr_key!("shortcuts.action.toggle_git_panel"),
        default_keys: &["secondary-shift-g"],
        contexts: CTX_GLOBAL,
        build_action: || Box::new(ToggleGitPanel),
    },
    ShortcutSpec {
        id: "toggle_outline_panel",
        category: tr_key!("shortcuts.category.navigation"),
        label: tr_key!("shortcuts.action.toggle_outline_panel"),
        default_keys: &["secondary-shift-e"],
        contexts: CTX_GLOBAL,
        build_action: || Box::new(ToggleOutlinePanel),
    },
    ShortcutSpec {
        id: "show_problems",
        category: tr_key!("shortcuts.category.navigation"),
        label: tr_key!("shortcuts.action.show_problems"),
        default_keys: &[],
        contexts: CTX_GLOBAL,
        build_action: || Box::new(super::ShowProblems),
    },
    ShortcutSpec {
        id: "open_branch_switcher",
        category: tr_key!("shortcuts.category.navigation"),
        label: tr_key!("shortcuts.action.open_branch_switcher"),
        default_keys: &["secondary-shift-b"],
        contexts: CTX_GLOBAL,
        build_action: || Box::new(OpenBranchSwitcher),
    },
    ShortcutSpec {
        id: "open_settings",
        category: tr_key!("shortcuts.category.navigation"),
        label: tr_key!("shortcuts.action.open_settings"),
        default_keys: &["secondary-,"],
        contexts: CTX_GLOBAL,
        build_action: || Box::new(OpenSettings),
    },
    ShortcutSpec {
        id: "open_theme_picker",
        category: tr_key!("shortcuts.category.navigation"),
        label: tr_key!("shortcuts.action.open_theme_picker"),
        default_keys: &["secondary-shift-k"],
        contexts: CTX_GLOBAL,
        build_action: || Box::new(OpenThemePicker),
    },
    ShortcutSpec {
        id: "toggle_theme",
        category: tr_key!("shortcuts.category.navigation"),
        label: tr_key!("shortcuts.action.toggle_theme"),
        default_keys: &["secondary-shift-t"],
        contexts: CTX_GLOBAL,
        build_action: || Box::new(ToggleTheme),
    },
    // Files & Tabs
    ShortcutSpec {
        id: "new_window",
        category: tr_key!("shortcuts.category.files_tabs"),
        label: tr_key!("shortcuts.action.new_window"),
        default_keys: &["secondary-shift-n"],
        contexts: CTX_GLOBAL,
        build_action: || Box::new(NewWindow),
    },
    ShortcutSpec {
        id: "new_tab",
        category: tr_key!("shortcuts.category.files_tabs"),
        label: tr_key!("shortcuts.action.new_tab"),
        default_keys: &["secondary-n"],
        contexts: CTX_GLOBAL,
        build_action: || Box::new(NewTab),
    },
    ShortcutSpec {
        id: "open_file",
        category: tr_key!("shortcuts.category.files_tabs"),
        label: tr_key!("shortcuts.action.open_file"),
        default_keys: &["secondary-o"],
        contexts: CTX_GLOBAL,
        build_action: || Box::new(OpenFile),
    },
    ShortcutSpec {
        id: "open_folder",
        category: tr_key!("shortcuts.category.files_tabs"),
        label: tr_key!("shortcuts.action.open_folder"),
        default_keys: &["secondary-shift-o"],
        contexts: CTX_GLOBAL,
        build_action: || Box::new(OpenFolder),
    },
    ShortcutSpec {
        id: "connect_ssh_host",
        category: tr_key!("shortcuts.category.files_tabs"),
        label: tr_key!("shortcuts.action.connect_ssh_host"),
        default_keys: &[],
        contexts: CTX_GLOBAL,
        build_action: || Box::new(super::ConnectSshHost),
    },
    ShortcutSpec {
        id: "save_file",
        category: tr_key!("shortcuts.category.files_tabs"),
        label: tr_key!("shortcuts.action.save_file"),
        default_keys: &["secondary-s"],
        contexts: CTX_GLOBAL,
        build_action: || Box::new(SaveFile),
    },
    ShortcutSpec {
        id: "save_file_as",
        category: tr_key!("shortcuts.category.files_tabs"),
        label: tr_key!("shortcuts.action.save_file_as"),
        default_keys: &["secondary-shift-s"],
        contexts: CTX_GLOBAL,
        build_action: || Box::new(SaveFileAs),
    },
    ShortcutSpec {
        id: "close_tab",
        category: tr_key!("shortcuts.category.files_tabs"),
        label: tr_key!("shortcuts.action.close_tab"),
        default_keys: &["secondary-w"],
        contexts: CTX_GLOBAL,
        build_action: || Box::new(CloseTab),
    },
    ShortcutSpec {
        id: "reopen_closed_tab",
        category: tr_key!("shortcuts.category.files_tabs"),
        label: tr_key!("shortcuts.action.reopen_closed_tab"),
        default_keys: &["secondary-shift-w"],
        contexts: CTX_GLOBAL,
        build_action: || Box::new(ReopenClosedTab),
    },
    ShortcutSpec {
        id: "close_window",
        category: tr_key!("shortcuts.category.files_tabs"),
        label: tr_key!("shortcuts.action.close_window"),
        default_keys: &["secondary-alt-w"],
        contexts: CTX_GLOBAL,
        build_action: || Box::new(CloseWindow),
    },
    ShortcutSpec {
        id: "next_tab",
        category: tr_key!("shortcuts.category.files_tabs"),
        label: tr_key!("shortcuts.action.next_tab"),
        default_keys: &["ctrl-tab", "secondary-alt-right"],
        contexts: CTX_GLOBAL,
        build_action: || Box::new(NextTab),
    },
    ShortcutSpec {
        id: "prev_tab",
        category: tr_key!("shortcuts.category.files_tabs"),
        label: tr_key!("shortcuts.action.prev_tab"),
        default_keys: &["ctrl-shift-tab", "secondary-alt-left"],
        contexts: CTX_GLOBAL,
        build_action: || Box::new(PrevTab),
    },
    // Editor
    ShortcutSpec {
        id: "select_next_occurrence",
        category: tr_key!("shortcuts.category.editor"),
        label: tr_key!("shortcuts.action.select_next_occurrence"),
        default_keys: &["secondary-d"],
        contexts: CTX_EDITOR_MODE,
        build_action: || Box::new(SelectNextOccurrence),
    },
    ShortcutSpec {
        id: "select_all_occurrences",
        category: tr_key!("shortcuts.category.editor"),
        label: tr_key!("shortcuts.action.select_all_occurrences"),
        default_keys: &["secondary-ctrl-g"],
        contexts: CTX_EDITOR_MODE,
        build_action: || Box::new(SelectAllOccurrences),
    },
    editor_spec(
        "add_cursor_above",
        tr_key!("shortcuts.action.add_cursor_above"),
        &["secondary-alt-up"],
        || Box::new(AddCursorAbove),
    ),
    editor_spec(
        "add_cursor_below",
        tr_key!("shortcuts.action.add_cursor_below"),
        &["secondary-alt-down"],
        || Box::new(AddCursorBelow),
    ),
    ShortcutSpec {
        id: "edit_with_agent",
        category: tr_key!("shortcuts.category.editor"),
        label: tr_key!("shortcuts.action.edit_with_agent"),
        default_keys: &["secondary-shift-i"],
        contexts: CTX_GLOBAL_AND_EDITOR,
        build_action: || Box::new(EditWithAgent),
    },
    editor_spec(
        "format_document",
        tr_key!("shortcuts.action.format_document"),
        &["alt-shift-f"],
        || Box::new(FormatDocument),
    ),
    ShortcutSpec {
        id: "fold",
        category: tr_key!("shortcuts.category.editor"),
        label: tr_key!("shortcuts.action.fold"),
        default_keys: &["alt-secondary-["],
        contexts: CTX_EDITOR_MODE,
        build_action: || Box::new(FoldAtCursor),
    },
    ShortcutSpec {
        id: "unfold",
        category: tr_key!("shortcuts.category.editor"),
        label: tr_key!("shortcuts.action.unfold"),
        default_keys: &["alt-secondary-]"],
        contexts: CTX_EDITOR_MODE,
        build_action: || Box::new(UnfoldAtCursor),
    },
    ShortcutSpec {
        id: "fold_all",
        category: tr_key!("shortcuts.category.editor"),
        label: tr_key!("shortcuts.action.fold_all"),
        default_keys: &["secondary-k secondary-0"],
        contexts: CTX_EDITOR_MODE,
        build_action: || Box::new(FoldAll),
    },
    ShortcutSpec {
        id: "unfold_all",
        category: tr_key!("shortcuts.category.editor"),
        label: tr_key!("shortcuts.action.unfold_all"),
        default_keys: &["secondary-k secondary-j"],
        contexts: CTX_EDITOR_MODE,
        build_action: || Box::new(UnfoldAll),
    },
    editor_spec(
        "toggle_line_comment",
        tr_key!("shortcuts.action.toggle_line_comment"),
        &["secondary-/", "secondary-shift-/", "secondary-shift-7"],
        || Box::new(ToggleLineComment),
    ),
    editor_spec(
        "go_to_definition",
        tr_key!("shortcuts.action.go_to_definition"),
        &["f12"],
        || Box::new(GoToDefinition),
    ),
    editor_spec(
        "find_references",
        tr_key!("shortcuts.action.find_references"),
        &["shift-f12"],
        || Box::new(super::FindReferences),
    ),
    editor_spec(
        "rename_symbol",
        tr_key!("shortcuts.action.rename_symbol"),
        &["f2"],
        || Box::new(super::RenameSymbol),
    ),
    unbound! { "next_conflict", tr_key!("shortcuts.action.next_conflict"), NextConflict },
    unbound! { "previous_conflict", tr_key!("shortcuts.action.previous_conflict"), PreviousConflict },
    unbound! { "accept_current", tr_key!("shortcuts.action.accept_current"), AcceptCurrentConflictSide },
    unbound! { "accept_incoming", tr_key!("shortcuts.action.accept_incoming"), AcceptIncomingConflictSide },
    unbound! { "accept_both", tr_key!("shortcuts.action.accept_both"), AcceptBothConflictSides },
    unbound! { "resolve_conflict", tr_key!("shortcuts.action.resolve_conflict"), ResolveConflictWithAgent },
    unbound! { "resolve_all_conflicts", tr_key!("shortcuts.action.resolve_all_conflicts"), ResolveAllConflictsWithAgent },
    editor_spec(
        "edit_color_at_cursor",
        tr_key!("shortcuts.action.edit_color_at_cursor"),
        &["secondary-shift-c"],
        || Box::new(EditColorAtCursor),
    ),
    editor_spec(
        "show_completions",
        tr_key!("shortcuts.action.show_completions"),
        &["ctrl-space"],
        || Box::new(ShowCompletions),
    ),
    ShortcutSpec {
        id: "find_in_file",
        category: tr_key!("shortcuts.category.editor"),
        label: tr_key!("shortcuts.action.find_in_file"),
        default_keys: &["secondary-f"],
        contexts: CTX_GLOBAL,
        build_action: || Box::new(Search),
    },
    editor_spec(
        "move_line_up",
        tr_key!("shortcuts.action.move_line_up"),
        &["alt-up"],
        || Box::new(MoveLineUp),
    ),
    editor_spec(
        "move_line_down",
        tr_key!("shortcuts.action.move_line_down"),
        &["alt-down"],
        || Box::new(MoveLineDown),
    ),
    editor_spec(
        "duplicate_line_up",
        tr_key!("shortcuts.action.duplicate_line_up"),
        &["alt-shift-up"],
        || Box::new(DuplicateLineUp),
    ),
    editor_spec(
        "duplicate_line_down",
        tr_key!("shortcuts.action.duplicate_line_down"),
        &["alt-shift-down"],
        || Box::new(DuplicateLineDown),
    ),
    ShortcutSpec {
        id: "toggle_soft_wrap",
        category: tr_key!("shortcuts.category.editor"),
        label: tr_key!("shortcuts.action.toggle_soft_wrap"),
        default_keys: &["alt-z"],
        contexts: CTX_GLOBAL,
        build_action: || Box::new(ToggleSoftWrap),
    },
    ShortcutSpec {
        id: "toggle_show_whitespace",
        category: tr_key!("shortcuts.category.editor"),
        label: tr_key!("shortcuts.action.toggle_show_whitespace"),
        default_keys: &[],
        contexts: CTX_GLOBAL,
        build_action: || Box::new(ToggleShowWhitespace),
    },
    ShortcutSpec {
        id: "toggle_minimap",
        category: tr_key!("shortcuts.category.editor"),
        label: tr_key!("shortcuts.action.toggle_minimap"),
        default_keys: &[],
        contexts: CTX_GLOBAL,
        build_action: || Box::new(ToggleMinimap),
    },
    ShortcutSpec {
        id: "toggle_autosave",
        category: tr_key!("shortcuts.category.editor"),
        label: tr_key!("shortcuts.action.toggle_autosave"),
        default_keys: &[],
        contexts: CTX_GLOBAL,
        build_action: || Box::new(ToggleAutosave),
    },
    // View & Panels
    ShortcutSpec {
        id: "toggle_sidebar",
        category: tr_key!("shortcuts.category.view_panels"),
        label: tr_key!("shortcuts.action.toggle_sidebar"),
        default_keys: &["secondary-b"],
        contexts: CTX_GLOBAL,
        build_action: || Box::new(ToggleSidebar),
    },
    ShortcutSpec {
        id: "toggle_sidebar_position",
        category: tr_key!("shortcuts.category.view_panels"),
        label: tr_key!("shortcuts.action.toggle_sidebar_position"),
        default_keys: &[],
        contexts: CTX_GLOBAL,
        build_action: || Box::new(ToggleSidebarPosition),
    },
    ShortcutSpec {
        id: "toggle_agent_dock",
        category: tr_key!("shortcuts.category.view_panels"),
        label: tr_key!("shortcuts.action.toggle_agent_dock"),
        default_keys: &["secondary-l"],
        contexts: CTX_GLOBAL,
        build_action: || Box::new(ToggleAgentDock),
    },
    ShortcutSpec {
        id: "toggle_agent_fullscreen",
        category: tr_key!("shortcuts.category.view_panels"),
        label: tr_key!("shortcuts.action.toggle_agent_fullscreen"),
        default_keys: &["secondary-i"],
        contexts: CTX_GLOBAL,
        build_action: || Box::new(ToggleAgentFullscreen),
    },
    ShortcutSpec {
        id: "open_creso_pilot",
        category: tr_key!("shortcuts.category.view_panels"),
        label: tr_key!("shortcuts.action.open_creso_pilot"),
        default_keys: &["secondary-alt-p"],
        contexts: CTX_GLOBAL,
        build_action: || Box::new(OpenCresoPilot),
    },
    ShortcutSpec {
        id: "attach_selection_to_agent",
        category: tr_key!("shortcuts.category.view_panels"),
        label: tr_key!("shortcuts.action.attach_selection_to_agent"),
        default_keys: &["secondary-shift-l"],
        contexts: CTX_GLOBAL_EDITOR_AND_TERMINAL,
        build_action: || Box::new(AttachSelectionToAgent),
    },
    ShortcutSpec {
        id: "steer_agent_prompt",
        category: tr_key!("shortcuts.category.view_panels"),
        label: tr_key!("shortcuts.action.steer_agent_prompt"),
        default_keys: &["secondary-enter"],
        contexts: CTX_AGENT_COMPOSER,
        build_action: || Box::new(SteerAgentPrompt),
    },
    ShortcutSpec {
        id: "toggle_terminal",
        category: tr_key!("shortcuts.category.view_panels"),
        label: tr_key!("shortcuts.action.toggle_terminal"),
        default_keys: &["secondary-y"],
        contexts: CTX_GLOBAL,
        build_action: || Box::new(ToggleTerminal),
    },
    ShortcutSpec {
        id: "run_task",
        category: tr_key!("shortcuts.category.view_panels"),
        label: tr_key!("shortcuts.action.run_task"),
        default_keys: &["secondary-alt-r"],
        contexts: CTX_GLOBAL_EDITOR_AND_TERMINAL,
        build_action: || Box::new(RunTask),
    },
    ShortcutSpec {
        id: "find_in_terminal",
        category: tr_key!("shortcuts.category.view_panels"),
        label: tr_key!("shortcuts.action.find_in_terminal"),
        default_keys: &["secondary-f"],
        contexts: CTX_TERMINAL,
        build_action: || Box::new(FindInTerminal),
    },
    ShortcutSpec {
        id: "toggle_split_editor",
        category: tr_key!("shortcuts.category.view_panels"),
        label: tr_key!("shortcuts.action.toggle_split_editor"),
        default_keys: &["secondary-\\"],
        contexts: CTX_GLOBAL,
        build_action: || Box::new(ToggleSplitEditor),
    },
    ShortcutSpec {
        id: "focus_other_pane",
        category: tr_key!("shortcuts.category.view_panels"),
        label: tr_key!("shortcuts.action.focus_other_pane"),
        default_keys: &[],
        contexts: CTX_GLOBAL,
        build_action: || Box::new(FocusOtherPane),
    },
    ShortcutSpec {
        id: "zoom_in",
        category: tr_key!("shortcuts.category.view_panels"),
        label: tr_key!("shortcuts.action.zoom_in"),
        default_keys: &["secondary-+", "secondary-=", "secondary-shift-="],
        contexts: CTX_GLOBAL,
        build_action: || Box::new(ZoomIn),
    },
    ShortcutSpec {
        id: "zoom_out",
        category: tr_key!("shortcuts.category.view_panels"),
        label: tr_key!("shortcuts.action.zoom_out"),
        default_keys: &["secondary--"],
        contexts: CTX_GLOBAL,
        build_action: || Box::new(ZoomOut),
    },
    ShortcutSpec {
        id: "zoom_reset",
        category: tr_key!("shortcuts.category.view_panels"),
        label: tr_key!("shortcuts.action.zoom_reset"),
        default_keys: &["secondary-0"],
        contexts: CTX_GLOBAL,
        build_action: || Box::new(ZoomReset),
    },
    ShortcutSpec {
        id: "refresh_explorer",
        category: tr_key!("shortcuts.category.view_panels"),
        label: tr_key!("shortcuts.action.refresh_explorer"),
        default_keys: &["secondary-shift-r"],
        contexts: CTX_GLOBAL,
        build_action: || Box::new(RefreshExplorer),
    },
    // Sidebar Explorer
    ShortcutSpec {
        id: "sidebar_rename",
        category: tr_key!("shortcuts.category.sidebar_explorer"),
        label: tr_key!("shortcuts.action.sidebar_rename"),
        default_keys: &["enter"],
        contexts: CTX_SIDEBAR,
        build_action: || Box::new(SidebarRenameSelected),
    },
    ShortcutSpec {
        id: "sidebar_delete",
        category: tr_key!("shortcuts.category.sidebar_explorer"),
        label: tr_key!("shortcuts.action.sidebar_delete"),
        default_keys: &["secondary-backspace", "delete"],
        contexts: CTX_SIDEBAR,
        build_action: || Box::new(SidebarDeleteSelected),
    },
    ShortcutSpec {
        id: "sidebar_duplicate",
        category: tr_key!("shortcuts.category.sidebar_explorer"),
        label: tr_key!("shortcuts.action.sidebar_duplicate"),
        default_keys: &["secondary-d"],
        contexts: CTX_SIDEBAR,
        build_action: || Box::new(SidebarDuplicateSelected),
    },
    ShortcutSpec {
        id: "sidebar_copy",
        category: tr_key!("shortcuts.category.sidebar_explorer"),
        label: tr_key!("shortcuts.action.sidebar_copy"),
        default_keys: &["secondary-c"],
        contexts: CTX_SIDEBAR,
        build_action: || Box::new(SidebarCopySelected),
    },
    ShortcutSpec {
        id: "sidebar_paste",
        category: tr_key!("shortcuts.category.sidebar_explorer"),
        label: tr_key!("shortcuts.action.sidebar_paste"),
        default_keys: &["secondary-v"],
        contexts: CTX_SIDEBAR,
        build_action: || Box::new(SidebarPasteFiles),
    },
    // Cursor Movement (braces keep rustfmt from spreading each entry over five lines)
    motion! { "move_left", tr_key!("shortcuts.action.move_left"), &["left"], MoveLeft },
    motion! { "move_right", tr_key!("shortcuts.action.move_right"), &["right"], MoveRight },
    motion! { "move_up", tr_key!("shortcuts.action.move_up"), &["up"], MoveUp },
    motion! { "move_down", tr_key!("shortcuts.action.move_down"), &["down"], MoveDown },
    motion! { "move_word_left", tr_key!("shortcuts.action.move_word_left"), &["alt-left"], MoveToPreviousWord },
    motion! { "move_word_right", tr_key!("shortcuts.action.move_word_right"), &["alt-right"], MoveToNextWord },
    motion! { "move_line_start", tr_key!("shortcuts.action.move_line_start"), LINE_START, MoveHome },
    motion! { "move_line_end", tr_key!("shortcuts.action.move_line_end"), LINE_END, MoveEnd },
    motion! { "move_buffer_start", tr_key!("shortcuts.action.move_buffer_start"), &["secondary-up"], MoveToStart },
    motion! { "move_buffer_end", tr_key!("shortcuts.action.move_buffer_end"), &["secondary-down"], MoveToEnd },
    motion! { "page_up", tr_key!("shortcuts.action.page_up"), &["pageup"], MovePageUp },
    motion! { "page_down", tr_key!("shortcuts.action.page_down"), &["pagedown"], MovePageDown },
    motion! { "delete_to_end_of_line", tr_key!("shortcuts.action.delete_to_end_of_line"), DELETE_EOL, DeleteToEndOfLine },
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
