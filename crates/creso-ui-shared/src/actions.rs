//! Global actions, shortcut catalog, and dynamic keybindings for CresoEdit.
//!
//! Shortcuts are written with `secondary-` for the main modifier: Cmd on macOS, Ctrl or Super on
//! Linux, depending on the [`KeyStyle`] in effect.
//!
//! # Stable action IDs (frozen for 1.0)
//!
//! Every customizable action has a list of keys ([`effective_keys`]): its defaults
//! ([`default_keys`]) until the user changes them in Settings → Shortcuts.
//!
//! Keys in `config.toml` → `[keybindings]` are the [`ShortcutSpec::id`] strings from
//! [`SHORTCUT_SPECS`] (`snake_case`, e.g. `quick_open`, `toggle_agent_dock`). After 1.0 these IDs
//! must not be renamed silently; add a new ID and leave the old one as an alias if a rename is
//! ever required.

mod bindings;
mod conflicts;
pub mod custom_editor;
mod custom_editor_bindings;
mod defaults;
pub mod extension_keys;
mod key_list;
mod keymap;
mod labels;
mod navigation;
mod preset;
#[cfg(test)]
mod shortcut_docs;
mod shortcut_specs;
mod style;
pub mod video_view;

use creso_kit::Keystroke;

pub use self::bindings::SearchToggle;
pub use self::conflicts::{
    AcceptBothConflictSides, AcceptCurrentConflictSide, AcceptIncomingConflictSide, NextConflict,
    PreviousConflict, ResolveAllConflictsWithAgent, ResolveConflictWithAgent,
};
pub use self::defaults::{default_keys, prebound_keys};
pub use self::extension_keys::{ExtensionShortcut, RunExtensionCommand};
pub use self::key_list::{
    KeyEdit, edited_keys, effective_keys, effective_keys_in, override_for, primary_key,
};
pub use self::keymap::{bind_initial_keys, rebind_keys};
pub use self::labels::shortcut_text;
pub use self::navigation::{FindReferences, RenameSymbol, ShowProblems};
pub use self::shortcut_specs::{SHORTCUT_SPECS, ShortcutSpec};
pub use self::style::{KeyStyle, format_binding, is_command_click, resolve_binding, same_binding};

creso_kit::actions!(
    creso,
    [
        #[derive(Eq)]
        Quit,
        #[derive(Eq)]
        NewWindow,
        #[derive(Eq)]
        NewTab,
        #[derive(Eq)]
        OpenFile,
        #[derive(Eq)]
        OpenFolder,
        #[derive(Eq)]
        OpenFolderInNewWindow,
        #[derive(Eq)]
        ConnectSshHost,
        #[derive(Eq)]
        SaveFile,
        #[derive(Eq)]
        SaveFileAs,
        #[derive(Eq)]
        CloseTab,
        #[derive(Eq)]
        ReopenClosedTab,
        #[derive(Eq)]
        NextTab,
        #[derive(Eq)]
        PrevTab,
        #[derive(Eq)]
        ToggleTheme,
        #[derive(Eq)]
        OpenThemePicker,
        #[derive(Eq)]
        ToggleSoftWrap,
        #[derive(Eq)]
        ToggleShowWhitespace,
        #[derive(Eq)]
        ToggleMinimap,
        #[derive(Eq)]
        ToggleAutosave,
        #[derive(Eq)]
        ToggleSplitEditor,
        #[derive(Eq)]
        ToggleSidebar,
        #[derive(Eq)]
        ToggleSidebarPosition,
        #[derive(Eq)]
        ToggleAgentDock,
        #[derive(Eq)]
        ToggleAgentFullscreen,
        #[derive(Eq)]
        RenameAgentChat,
        #[derive(Eq)]
        ArchiveAgentChat,
        #[derive(Eq)]
        ToggleAgentChatMark,
        #[derive(Eq)]
        OpenCresoPilot,
        #[derive(Eq)]
        AttachSelectionToAgent,
        #[derive(Eq)]
        EditWithAgent,
        #[derive(Eq)]
        SteerAgentPrompt,
        #[derive(Eq)]
        ToggleTerminal,
        #[derive(Eq)]
        RunTask,
        #[derive(Eq)]
        FindInTerminal,
        #[derive(Eq)]
        ToggleFullscreen,
        #[derive(Eq)]
        MinimizeWindow,
        #[derive(Eq)]
        ZoomWindow,
        #[derive(Eq)]
        CloseWindow,
        #[derive(Eq)]
        ZoomIn,
        #[derive(Eq)]
        ZoomOut,
        #[derive(Eq)]
        ZoomReset,
        #[derive(Eq)]
        OpenSettings,
        #[derive(Eq)]
        ReportBug,
        #[derive(Eq)]
        RunSetupWizard,
        #[derive(Eq)]
        QuickOpen,
        #[derive(Eq)]
        GoBack,
        #[derive(Eq)]
        GoForward,
        #[derive(Eq)]
        FocusProjectSearch,
        #[derive(Eq)]
        ToggleProjectManager,
        #[derive(Eq)]
        ToggleGitPanel,
        #[derive(Eq)]
        ToggleOutlinePanel,
        #[derive(Eq)]
        OpenBranchSwitcher,
        #[derive(Eq)]
        RefreshExplorer,
        #[derive(Eq)]
        DismissModal,
        #[derive(Eq)]
        CloseFileFind,
        #[derive(Eq)]
        CycleFindField,
        #[derive(Eq)]
        ToggleSearchMatchCase,
        #[derive(Eq)]
        ToggleSearchRegex,
        #[derive(Eq)]
        ToggleSearchWholeWord,
        #[derive(Eq)]
        FormatDocument,
        #[derive(Eq)]
        FoldAtCursor,
        #[derive(Eq)]
        UnfoldAtCursor,
        #[derive(Eq)]
        FoldAll,
        #[derive(Eq)]
        UnfoldAll,
        #[derive(Eq)]
        SelectNextOccurrence,
        #[derive(Eq)]
        SelectAllOccurrences,
        #[derive(Eq)]
        MoveLineUp,
        #[derive(Eq)]
        MoveLineDown,
        #[derive(Eq)]
        DuplicateLineUp,
        #[derive(Eq)]
        DuplicateLineDown,
        #[derive(Eq)]
        ToggleLineComment,
        #[derive(Eq)]
        SidebarNewFile,
        #[derive(Eq)]
        SidebarNewFolder,
        #[derive(Eq)]
        SidebarRenameSelected,
        #[derive(Eq)]
        SidebarDeleteSelected,
        #[derive(Eq)]
        SidebarCopySelected,
        #[derive(Eq)]
        SidebarPasteFiles,
        #[derive(Eq)]
        SidebarDuplicateSelected,
        #[derive(Eq)]
        SidebarRevealInFinder,
        #[derive(Eq)]
        OpenExternalTerminal,
        #[derive(Eq)]
        OpenIntegratedTerminal,
        #[derive(Eq)]
        CopyAbsolutePath,
        #[derive(Eq)]
        CopyRelativePath,
        #[derive(Eq)]
        ShowLocalHistory,
        #[derive(Eq)]
        GitStageSelected,
        #[derive(Eq)]
        GitUnstageSelected,
        #[derive(Eq)]
        GitDiscardSelected,
        #[derive(Eq)]
        GitOursSelected,
        #[derive(Eq)]
        GitTheirsSelected,
        #[derive(Eq)]
        GitOpenSelected,
        #[derive(Eq)]
        SidebarSelectPrev,
        #[derive(Eq)]
        SidebarSelectNext,
        #[derive(Eq)]
        SidebarExtendPrev,
        #[derive(Eq)]
        SidebarExtendNext,
        #[derive(Eq)]
        ModalSelectPrev,
        #[derive(Eq)]
        ModalSelectNext,
        #[derive(Eq)]
        TerminalSendTab,
        #[derive(Eq)]
        TerminalSendBackTab,
        #[derive(Eq)]
        TerminalCopy,
        #[derive(Eq)]
        TerminalPaste,
        #[derive(Eq)]
        TerminalClear,
        #[derive(Eq)]
        ToggleStatusBarGit,
        #[derive(Eq)]
        ToggleStatusBarGitIdentity,
        #[derive(Eq)]
        ToggleStatusBarEnvironment,
        #[derive(Eq)]
        ToggleStatusBarFilePath,
        #[derive(Eq)]
        ToggleStatusBarNotice,
        #[derive(Eq)]
        ToggleStatusBarCursor,
        #[derive(Eq)]
        ToggleStatusBarZoom,
        #[derive(Eq)]
        ToggleStatusBarEncoding,
        #[derive(Eq)]
        ToggleStatusBarLineEnding,
        #[derive(Eq)]
        ToggleStatusBarLanguage,
        #[derive(Eq)]
        ToggleStatusBarAutosave,
        #[derive(Eq)]
        ToggleStatusBarSoftWrap,
        #[derive(Eq)]
        ToggleStatusBarFileDisplay,
        #[derive(Eq)]
        ToggleStatusBarTheme,
        #[derive(Eq)]
        ToggleStatusBarSettings,
        #[derive(Eq)]
        ImageToolbarTop,
        #[derive(Eq)]
        ImageToolbarBottom,
        #[derive(Eq)]
        ToggleTabIcons,
        #[derive(Eq)]
        ToggleTabCloseButton,
        #[derive(Eq)]
        TogglePreviewTabs,
        #[derive(Eq)]
        EditColorAtCursor,
        #[derive(Eq)]
        FocusOtherPane,
        #[derive(Eq)]
        OpenCommandSearch,
    ]
);

/// Category of the cursor movement actions, whose default keys the input component binds.
pub const CURSOR_MOVEMENT: creso_i18n::Key = tr_key!("shortcuts.category.cursor_movement");

/// Key context string attached to the focusable file tree container in the sidebar.
pub const SIDEBAR_TREE_CONTEXT: &str = "SidebarTree";
/// Key context string attached to floating modals (Spotlight Quick Open, Project Manager, Branches).
pub const MODAL_LIST_CONTEXT: &str = "ModalList";
/// Key context string attached to the Project Search sidebar panel.
pub const PROJECT_SEARCH_CONTEXT: &str = "ProjectSearch";
/// Key context string attached to the active code editor (`creso-kit` Input in editor mode).
pub const EDITOR_CONTEXT: &str = "Input";
pub const AGENT_COMPOSER_CONTEXT: &str = "AgentComposer";
/// Key context string attached to the interactive PTY terminal canvas.
pub const TERMINAL_CONTEXT: &str = "Terminal";
/// Key context of the terminal panel's find bar (next to the `FileFind` context of every find bar).
pub const TERMINAL_FIND_CONTEXT: &str = "TerminalFind";

/// Tracked `(keystroke, context)` pair registered by customizable shortcut rules so changing a
/// binding can cleanly disable the previous keystroke via [`NoAction`](creso_kit::NoAction).
pub type BoundShortcutKey = (String, Option<&'static str>);

/// Formats a keybinding string (e.g. `"secondary-shift-p"`) for display in the style in effect:
/// `"⌘⇧P"` on macOS, `"Ctrl+Shift+P"` or `"Super+Shift+P"` on Linux.
pub fn format_shortcut_display(binding: &str) -> String {
    style::format_binding(binding, KeyStyle::current())
}

/// Converts a captured live GPUI [`Keystroke`] into a keybinding string for `config.toml`.
/// Returns `None` for bare modifier presses.
pub fn keystroke_to_binding_string(keystroke: &Keystroke) -> Option<String> {
    style::captured_binding(keystroke, KeyStyle::current())
}
