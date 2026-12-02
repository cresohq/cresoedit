//! Global actions, shortcut catalog, and dynamic macOS-first keybindings for CresoEdit.
//!
//! # Stable action IDs (frozen for 1.0)
//!
//! Keys in `config.toml` → `[keybindings]` are the [`ShortcutSpec::id`] strings from
//! [`SHORTCUT_SPECS`] (`snake_case`, e.g. `quick_open`, `toggle_agent_dock`). After 1.0 these IDs
//! must not be renamed silently; add a new ID and leave the old one as an alias if a rename is
//! ever required.

use std::collections::BTreeMap;
use std::rc::Rc;

use gpui_kit::component::input::{
    GoToDefinition, Paste, Redo, Search, SelectToEndOfLine, SelectToNextWordEnd,
    SelectToPreviousWordStart, SelectToStartOfLine, ShowCompletions, Undo,
};
use gpui_kit::{Action, App, KeyBinding, KeyBindingContextPredicate, Keystroke, NoAction};
use tracing::warn;

gpui_kit::actions!(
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
        AttachSelectionToAgent,
        #[derive(Eq)]
        ToggleTerminal,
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
        QuickOpen,
        #[derive(Eq)]
        FocusProjectSearch,
        #[derive(Eq)]
        ToggleProjectManager,
        #[derive(Eq)]
        ToggleGitPanel,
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
        FormatDocument,
        #[derive(Eq)]
        SelectNextOccurrence,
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
        ToggleStatusBarGit,
        #[derive(Eq)]
        ToggleStatusBarGitIdentity,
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
    ]
);

/// Key context string attached to the focusable file tree container in the sidebar.
pub(crate) const SIDEBAR_TREE_CONTEXT: &str = "SidebarTree";
/// Key context string attached to floating modals (Spotlight Quick Open, Project Manager, Branches).
pub(crate) const MODAL_LIST_CONTEXT: &str = "ModalList";
/// Key context string attached to the Project Search sidebar panel.
pub(crate) const PROJECT_SEARCH_CONTEXT: &str = "ProjectSearch";
/// Key context string attached to the active code editor (`gpui-kit` Input in editor mode).
pub(crate) const EDITOR_CONTEXT: &str = "Input";
pub(crate) const AGENT_COMPOSER_CONTEXT: &str = "AgentComposer";
/// Key context string attached to the interactive PTY terminal canvas.
pub(crate) const TERMINAL_CONTEXT: &str = "Terminal";

/// Tracked `(keystroke, context)` pair registered by customizable shortcut rules so changing a
/// binding can cleanly disable the previous keystroke via [`NoAction`].
pub(crate) type BoundShortcutKey = (String, Option<&'static str>);

/// Metadata and default binding for one user-customizable shortcut.
#[derive(Clone, Copy)]
pub(crate) struct ShortcutSpec {
    pub(crate) id: &'static str,
    pub(crate) category: &'static str,
    pub(crate) label: &'static str,
    pub(crate) default_key: &'static str,
    pub(crate) contexts: &'static [Option<&'static str>],
    pub(crate) build_action: fn() -> Box<dyn Action>,
}

const CTX_GLOBAL: &[Option<&str>] = &[None];
const CTX_GLOBAL_AND_EDITOR: &[Option<&str>] = &[None, Some(EDITOR_CONTEXT)];
const CTX_GLOBAL_EDITOR_AND_TERMINAL: &[Option<&str>] =
    &[None, Some(EDITOR_CONTEXT), Some(TERMINAL_CONTEXT)];
const CTX_EDITOR: &[Option<&str>] = &[Some(EDITOR_CONTEXT)];
const CTX_SIDEBAR: &[Option<&str>] = &[Some(SIDEBAR_TREE_CONTEXT)];

/// Ordered catalog of all user-configurable keyboard shortcuts shown in Settings → Shortcuts.
pub(crate) const SHORTCUT_SPECS: &[ShortcutSpec] = &[
    // Navigation
    ShortcutSpec {
        id: "quick_open",
        category: "Navigation",
        label: "Quick Open / Switch Tab",
        default_key: "cmd-t",
        contexts: CTX_GLOBAL,
        build_action: || Box::new(QuickOpen),
    },
    ShortcutSpec {
        id: "focus_project_search",
        category: "Navigation",
        label: "Find in Project",
        default_key: "cmd-shift-f",
        contexts: CTX_GLOBAL_AND_EDITOR,
        build_action: || Box::new(FocusProjectSearch),
    },
    ShortcutSpec {
        id: "toggle_project_manager",
        category: "Navigation",
        label: "Projects Sidebar",
        default_key: "cmd-shift-p",
        contexts: CTX_GLOBAL,
        build_action: || Box::new(ToggleProjectManager),
    },
    ShortcutSpec {
        id: "toggle_git_panel",
        category: "Navigation",
        label: "Git: Toggle Sidebar",
        default_key: "cmd-shift-g",
        contexts: CTX_GLOBAL,
        build_action: || Box::new(ToggleGitPanel),
    },
    ShortcutSpec {
        id: "open_branch_switcher",
        category: "Navigation",
        label: "Git: Switch Branch",
        default_key: "cmd-shift-b",
        contexts: CTX_GLOBAL,
        build_action: || Box::new(OpenBranchSwitcher),
    },
    ShortcutSpec {
        id: "open_settings",
        category: "Navigation",
        label: "Open Settings",
        default_key: "cmd-,",
        contexts: CTX_GLOBAL,
        build_action: || Box::new(OpenSettings),
    },
    ShortcutSpec {
        id: "open_theme_picker",
        category: "Navigation",
        label: "Color Theme Picker",
        default_key: "cmd-shift-k",
        contexts: CTX_GLOBAL,
        build_action: || Box::new(OpenThemePicker),
    },
    ShortcutSpec {
        id: "toggle_theme",
        category: "Navigation",
        label: "Toggle Light / Dark Theme",
        default_key: "cmd-shift-t",
        contexts: CTX_GLOBAL,
        build_action: || Box::new(ToggleTheme),
    },
    // Files & Tabs
    ShortcutSpec {
        id: "new_window",
        category: "Files & Tabs",
        label: "New Window",
        default_key: "cmd-shift-n",
        contexts: CTX_GLOBAL,
        build_action: || Box::new(NewWindow),
    },
    ShortcutSpec {
        id: "new_tab",
        category: "Files & Tabs",
        label: "New File",
        default_key: "cmd-n",
        contexts: CTX_GLOBAL,
        build_action: || Box::new(NewTab),
    },
    ShortcutSpec {
        id: "open_file",
        category: "Files & Tabs",
        label: "Open File",
        default_key: "cmd-o",
        contexts: CTX_GLOBAL,
        build_action: || Box::new(OpenFile),
    },
    ShortcutSpec {
        id: "open_folder",
        category: "Files & Tabs",
        label: "Open Project Folder",
        default_key: "cmd-shift-o",
        contexts: CTX_GLOBAL,
        build_action: || Box::new(OpenFolder),
    },
    ShortcutSpec {
        id: "save_file",
        category: "Files & Tabs",
        label: "Save File",
        default_key: "cmd-s",
        contexts: CTX_GLOBAL,
        build_action: || Box::new(SaveFile),
    },
    ShortcutSpec {
        id: "save_file_as",
        category: "Files & Tabs",
        label: "Save File As",
        default_key: "cmd-shift-s",
        contexts: CTX_GLOBAL,
        build_action: || Box::new(SaveFileAs),
    },
    ShortcutSpec {
        id: "close_tab",
        category: "Files & Tabs",
        label: "Close Tab",
        default_key: "cmd-w",
        contexts: CTX_GLOBAL,
        build_action: || Box::new(CloseTab),
    },
    ShortcutSpec {
        id: "reopen_closed_tab",
        category: "Files & Tabs",
        label: "Reopen Closed Tab",
        default_key: "cmd-shift-w",
        contexts: CTX_GLOBAL,
        build_action: || Box::new(ReopenClosedTab),
    },
    ShortcutSpec {
        id: "close_window",
        category: "Files & Tabs",
        label: "Close Window",
        default_key: "cmd-alt-w",
        contexts: CTX_GLOBAL,
        build_action: || Box::new(CloseWindow),
    },
    ShortcutSpec {
        id: "next_tab",
        category: "Files & Tabs",
        label: "Next Tab",
        default_key: "ctrl-tab",
        contexts: CTX_GLOBAL,
        build_action: || Box::new(NextTab),
    },
    ShortcutSpec {
        id: "prev_tab",
        category: "Files & Tabs",
        label: "Previous Tab",
        default_key: "ctrl-shift-tab",
        contexts: CTX_GLOBAL,
        build_action: || Box::new(PrevTab),
    },
    // Editor
    ShortcutSpec {
        id: "select_next_occurrence",
        category: "Editor",
        label: "Select Next Occurrence",
        default_key: "cmd-d",
        contexts: &[Some("Input && mode == editor")],
        build_action: || Box::new(SelectNextOccurrence),
    },
    ShortcutSpec {
        id: "format_document",
        category: "Editor",
        label: "Format Document",
        default_key: "alt-shift-f",
        contexts: CTX_EDITOR,
        build_action: || Box::new(FormatDocument),
    },
    ShortcutSpec {
        id: "toggle_line_comment",
        category: "Editor",
        label: "Toggle Line Comment",
        default_key: "cmd-/",
        contexts: CTX_EDITOR,
        build_action: || Box::new(ToggleLineComment),
    },
    ShortcutSpec {
        id: "go_to_definition",
        category: "Editor",
        label: "Go to Definition",
        default_key: "f12",
        contexts: CTX_EDITOR,
        build_action: || Box::new(GoToDefinition),
    },
    ShortcutSpec {
        id: "edit_color_at_cursor",
        category: "Editor",
        label: "Edit Color Under Cursor",
        default_key: "cmd-shift-c",
        contexts: CTX_EDITOR,
        build_action: || Box::new(EditColorAtCursor),
    },
    ShortcutSpec {
        id: "show_completions",
        category: "Editor",
        label: "Trigger Suggest",
        default_key: "ctrl-space",
        contexts: CTX_EDITOR,
        build_action: || Box::new(ShowCompletions),
    },
    ShortcutSpec {
        id: "find_in_file",
        category: "Editor",
        label: "Find in File",
        default_key: "cmd-f",
        contexts: CTX_GLOBAL,
        build_action: || Box::new(Search),
    },
    ShortcutSpec {
        id: "move_line_up",
        category: "Editor",
        label: "Move Line Up",
        default_key: "alt-up",
        contexts: CTX_EDITOR,
        build_action: || Box::new(MoveLineUp),
    },
    ShortcutSpec {
        id: "move_line_down",
        category: "Editor",
        label: "Move Line Down",
        default_key: "alt-down",
        contexts: CTX_EDITOR,
        build_action: || Box::new(MoveLineDown),
    },
    ShortcutSpec {
        id: "duplicate_line_up",
        category: "Editor",
        label: "Duplicate Line Up",
        default_key: "alt-shift-up",
        contexts: CTX_EDITOR,
        build_action: || Box::new(DuplicateLineUp),
    },
    ShortcutSpec {
        id: "duplicate_line_down",
        category: "Editor",
        label: "Duplicate Line Down",
        default_key: "alt-shift-down",
        contexts: CTX_EDITOR,
        build_action: || Box::new(DuplicateLineDown),
    },
    ShortcutSpec {
        id: "toggle_soft_wrap",
        category: "Editor",
        label: "Toggle Soft Wrap",
        default_key: "alt-z",
        contexts: CTX_GLOBAL,
        build_action: || Box::new(ToggleSoftWrap),
    },
    ShortcutSpec {
        id: "toggle_autosave",
        category: "Editor",
        label: "Toggle Instant Autosave",
        default_key: "",
        contexts: CTX_GLOBAL,
        build_action: || Box::new(ToggleAutosave),
    },
    // View & Panels
    ShortcutSpec {
        id: "toggle_sidebar",
        category: "View & Panels",
        label: "Toggle Sidebar",
        default_key: "cmd-b",
        contexts: CTX_GLOBAL,
        build_action: || Box::new(ToggleSidebar),
    },
    ShortcutSpec {
        id: "toggle_sidebar_position",
        category: "View & Panels",
        label: "Switch Sidebar Side",
        default_key: "",
        contexts: CTX_GLOBAL,
        build_action: || Box::new(ToggleSidebarPosition),
    },
    ShortcutSpec {
        id: "toggle_agent_dock",
        category: "View & Panels",
        label: "Toggle AI Agent Dock",
        default_key: "cmd-l",
        contexts: CTX_GLOBAL,
        build_action: || Box::new(ToggleAgentDock),
    },
    ShortcutSpec {
        id: "toggle_agent_fullscreen",
        category: "View & Panels",
        label: "Toggle Fullscreen AI Workspace",
        default_key: "cmd-i",
        contexts: CTX_GLOBAL,
        build_action: || Box::new(ToggleAgentFullscreen),
    },
    ShortcutSpec {
        id: "attach_selection_to_agent",
        category: "View & Panels",
        label: "Attach File / Selection to AI Agent",
        default_key: "cmd-shift-l",
        contexts: CTX_GLOBAL_EDITOR_AND_TERMINAL,
        build_action: || Box::new(AttachSelectionToAgent),
    },
    ShortcutSpec {
        id: "toggle_terminal",
        category: "View & Panels",
        label: "Toggle Terminal",
        default_key: "cmd-y",
        contexts: CTX_GLOBAL,
        build_action: || Box::new(ToggleTerminal),
    },
    ShortcutSpec {
        id: "toggle_split_editor",
        category: "View & Panels",
        label: "Toggle Split Editor",
        default_key: "cmd-\\",
        contexts: CTX_GLOBAL,
        build_action: || Box::new(ToggleSplitEditor),
    },
    ShortcutSpec {
        id: "zoom_in",
        category: "View & Panels",
        label: "Zoom In",
        default_key: "cmd-+",
        contexts: CTX_GLOBAL,
        build_action: || Box::new(ZoomIn),
    },
    ShortcutSpec {
        id: "zoom_out",
        category: "View & Panels",
        label: "Zoom Out",
        default_key: "cmd--",
        contexts: CTX_GLOBAL,
        build_action: || Box::new(ZoomOut),
    },
    ShortcutSpec {
        id: "zoom_reset",
        category: "View & Panels",
        label: "Reset Zoom (100%)",
        default_key: "cmd-0",
        contexts: CTX_GLOBAL,
        build_action: || Box::new(ZoomReset),
    },
    ShortcutSpec {
        id: "refresh_explorer",
        category: "View & Panels",
        label: "Refresh Explorer",
        default_key: "cmd-shift-r",
        contexts: CTX_GLOBAL,
        build_action: || Box::new(RefreshExplorer),
    },
    // Sidebar Explorer
    ShortcutSpec {
        id: "sidebar_rename",
        category: "Sidebar Explorer",
        label: "Rename Selected",
        default_key: "enter",
        contexts: CTX_SIDEBAR,
        build_action: || Box::new(SidebarRenameSelected),
    },
    ShortcutSpec {
        id: "sidebar_delete",
        category: "Sidebar Explorer",
        label: "Delete Selected",
        default_key: "cmd-backspace",
        contexts: CTX_SIDEBAR,
        build_action: || Box::new(SidebarDeleteSelected),
    },
    ShortcutSpec {
        id: "sidebar_duplicate",
        category: "Sidebar Explorer",
        label: "Duplicate Selected",
        default_key: "cmd-d",
        contexts: CTX_SIDEBAR,
        build_action: || Box::new(SidebarDuplicateSelected),
    },
    ShortcutSpec {
        id: "sidebar_copy",
        category: "Sidebar Explorer",
        label: "Copy Selected",
        default_key: "cmd-c",
        contexts: CTX_SIDEBAR,
        build_action: || Box::new(SidebarCopySelected),
    },
    ShortcutSpec {
        id: "sidebar_paste",
        category: "Sidebar Explorer",
        label: "Paste Files",
        default_key: "cmd-v",
        contexts: CTX_SIDEBAR,
        build_action: || Box::new(SidebarPasteFiles),
    },
];

/// Returns the currently active keybinding string for `spec`, applying any user override.
pub(crate) fn effective_shortcut(
    spec: &ShortcutSpec,
    overrides: &BTreeMap<String, String>,
) -> String {
    overrides
        .get(spec.id)
        .map_or_else(|| spec.default_key.to_owned(), |v| v.trim().to_owned())
}

/// Registers fixed internal keybindings plus all customizable shortcuts (with user overrides).
pub(crate) fn bind_initial_keys(
    overrides: &BTreeMap<String, String>,
    cx: &mut App,
) -> Vec<BoundShortcutKey> {
    cx.bind_keys(fixed_key_bindings());
    apply_customizable_keybindings(overrides, &[], cx)
}

/// Applies updated customizable shortcut bindings live, unbinding previously bound keys via
/// [`NoAction`] so changed shortcuts take effect immediately without restarting.
pub(crate) fn apply_customizable_keybindings(
    overrides: &BTreeMap<String, String>,
    previously_bound: &[BoundShortcutKey],
    cx: &mut App,
) -> Vec<BoundShortcutKey> {
    let mut bindings = Vec::new();

    for (old_key, ctx) in previously_bound {
        if let Some(binding) = load_binding(old_key, Box::new(NoAction), *ctx, cx) {
            bindings.push(binding);
        }
    }

    let mut newly_bound = Vec::new();
    for spec in SHORTCUT_SPECS {
        let key = effective_shortcut(spec, overrides);
        if key.is_empty() {
            continue;
        }
        for &ctx in spec.contexts {
            if let Some(binding) = load_binding(&key, (spec.build_action)(), ctx, cx) {
                bindings.push(binding);
                newly_bound.push((key.clone(), ctx));
            }
        }
    }

    // Keep convenient secondary alias `cmd-p` for Quick Open when user hasn't customized it.
    if !overrides.contains_key("quick_open")
        && let Some(binding) = load_binding("cmd-p", Box::new(QuickOpen), None, cx)
    {
        bindings.push(binding);
        newly_bound.push((String::from("cmd-p"), None));
    }

    cx.bind_keys(bindings);
    newly_bound
}

fn load_binding(
    keystroke: &str,
    action: Box<dyn Action>,
    context: Option<&str>,
    cx: &App,
) -> Option<KeyBinding> {
    let predicate = match context {
        Some(raw) => match KeyBindingContextPredicate::parse(raw) {
            Ok(parsed) => Some(Rc::new(parsed)),
            Err(err) => {
                warn!(context = raw, ?err, "Invalid keybinding context predicate");
                return None;
            }
        },
        None => None,
    };
    match KeyBinding::load(keystroke, action, predicate, false, None, cx) {
        Ok(binding) => Some(binding),
        Err(err) => {
            warn!(keystroke, ?err, "Ignoring invalid shortcut keystroke");
            None
        }
    }
}

/// Converts a captured live GPUI [`Keystroke`] into a canonical keybinding string (e.g.
/// `"cmd-shift-p"`). Returns `None` for bare modifier presses.
pub(crate) fn keystroke_to_binding_string(keystroke: &Keystroke) -> Option<String> {
    let key = keystroke.key.trim().to_ascii_lowercase();
    if key.is_empty()
        || matches!(
            key.as_str(),
            "shift"
                | "control"
                | "ctrl"
                | "alt"
                | "option"
                | "platform"
                | "command"
                | "cmd"
                | "meta"
                | "super"
                | "win"
                | "fn"
                | "capslock"
        )
    {
        return None;
    }

    let mut parts: Vec<&str> = Vec::with_capacity(6);
    if keystroke.modifiers.control {
        parts.push("ctrl");
    }
    if keystroke.modifiers.platform {
        parts.push("cmd");
    }
    if keystroke.modifiers.alt {
        parts.push("alt");
    }
    if keystroke.modifiers.shift {
        parts.push("shift");
    }
    if keystroke.modifiers.function {
        parts.push("fn");
    }
    parts.push(&key);
    Some(parts.join("-"))
}

/// Formats a GPUI keybinding string (e.g. `"cmd-shift-p"`) into a compact macOS glyph badge
/// (`"⌘⇧P"`).
pub(crate) fn format_shortcut_display(binding: &str) -> String {
    let trimmed = binding.trim();
    if trimmed.is_empty() {
        return String::from("Unbound");
    }
    if trimmed == "-" {
        return String::from("-");
    }

    let (modifier_str, key_part) = trimmed.strip_suffix("--").map_or_else(
        || {
            trimmed
                .rsplit_once('-')
                .map_or((None, trimmed), |(prefix, key)| (Some(prefix), key))
        },
        |prefix| (Some(prefix), "-"),
    );

    let mut out = String::new();
    if let Some(mods) = modifier_str {
        for part in mods.split('-').filter(|p| !p.is_empty()) {
            match part.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => out.push('⌃'),
                "alt" | "option" => out.push('⌥'),
                "shift" => out.push('⇧'),
                "cmd" | "super" | "win" | "secondary" => out.push('⌘'),
                "fn" => out.push_str("fn "),
                other => {
                    out.push_str(other);
                    out.push('-');
                }
            }
        }
    }

    let key_label = match key_part.to_ascii_lowercase().as_str() {
        "up" => "↑".to_owned(),
        "down" => "↓".to_owned(),
        "left" => "←".to_owned(),
        "right" => "→".to_owned(),
        "enter" | "return" => "↩".to_owned(),
        "backspace" => "⌫".to_owned(),
        "delete" => "⌦".to_owned(),
        "tab" => "⇥".to_owned(),
        "escape" => "Esc".to_owned(),
        "space" => "Space".to_owned(),
        other => other.to_ascii_uppercase(),
    };
    out.push_str(&key_label);
    out
}

fn fixed_key_bindings() -> Vec<KeyBinding> {
    vec![
        // Application & Window controls
        KeyBinding::new("cmd-q", Quit, None),
        KeyBinding::new("cmd-m", MinimizeWindow, None),
        KeyBinding::new("ctrl-cmd-f", ToggleFullscreen, None),
        // Modal & Find navigation
        KeyBinding::new("escape", DismissModal, None),
        KeyBinding::new("escape", CloseFileFind, Some("FileFind")),
        KeyBinding::new("escape", CloseFileFind, Some("FileFind && Input")),
        KeyBinding::new("tab", CycleFindField, Some("FileFind && Input")),
        KeyBinding::new("shift-tab", CycleFindField, Some("FileFind && Input")),
        // Zoom keyboard layout aliases (US & German QWERTZ)
        KeyBinding::new("cmd-=", ZoomIn, None),
        KeyBinding::new("cmd-shift-=", ZoomIn, None),
        // Standard macOS Option+Cmd+Left/Right tab cycling aliases alongside Ctrl+Tab
        KeyBinding::new("cmd-alt-right", NextTab, None),
        KeyBinding::new("cmd-alt-left", PrevTab, None),
        // Toggle Line Comment keyboard layout aliases (German QWERTZ Shift+7 = `/`)
        KeyBinding::new(
            "cmd-shift-/",
            ToggleLineComment,
            Some("Input && mode == editor"),
        ),
        KeyBinding::new(
            "cmd-shift-7",
            ToggleLineComment,
            Some("Input && mode == editor"),
        ),
        // Reinforced macOS editor selection/history bindings
        KeyBinding::new(
            "shift-alt-left",
            SelectToPreviousWordStart,
            Some(EDITOR_CONTEXT),
        ),
        KeyBinding::new("shift-alt-right", SelectToNextWordEnd, Some(EDITOR_CONTEXT)),
        KeyBinding::new("shift-cmd-left", SelectToStartOfLine, Some(EDITOR_CONTEXT)),
        KeyBinding::new("shift-cmd-right", SelectToEndOfLine, Some(EDITOR_CONTEXT)),
        KeyBinding::new("cmd-z", Undo, Some(EDITOR_CONTEXT)),
        KeyBinding::new("cmd-shift-z", Redo, Some(EDITOR_CONTEXT)),
        #[cfg(target_os = "macos")]
        KeyBinding::new("ctrl-v", Paste, Some("AgentComposer > Input")),
        // Plain-text paste (agent composer skips attachments when Shift is held)
        KeyBinding::new("cmd-shift-v", Paste, Some(EDITOR_CONTEXT)),
        KeyBinding::new("ctrl-shift-v", Paste, Some(EDITOR_CONTEXT)),
        // Sidebar navigation & history bindings
        KeyBinding::new("delete", SidebarDeleteSelected, Some(SIDEBAR_TREE_CONTEXT)),
        KeyBinding::new("cmd-z", Undo, Some(SIDEBAR_TREE_CONTEXT)),
        KeyBinding::new("cmd-shift-z", Redo, Some(SIDEBAR_TREE_CONTEXT)),
        KeyBinding::new("up", SidebarSelectPrev, Some(SIDEBAR_TREE_CONTEXT)),
        KeyBinding::new("down", SidebarSelectNext, Some(SIDEBAR_TREE_CONTEXT)),
        KeyBinding::new("shift-up", SidebarExtendPrev, Some(SIDEBAR_TREE_CONTEXT)),
        KeyBinding::new("shift-down", SidebarExtendNext, Some(SIDEBAR_TREE_CONTEXT)),
        // Terminal Tab completion (overrides Root's global focus-next Tab binding)
        KeyBinding::new("tab", TerminalSendTab, Some(TERMINAL_CONTEXT)),
        KeyBinding::new("shift-tab", TerminalSendBackTab, Some(TERMINAL_CONTEXT)),
        // Modal list navigation (Spotlight Quick Open, Branch Switcher)
        KeyBinding::new("up", ModalSelectPrev, Some(MODAL_LIST_CONTEXT)),
        KeyBinding::new("down", ModalSelectNext, Some(MODAL_LIST_CONTEXT)),
        KeyBinding::new("up", ModalSelectPrev, Some("ModalList && Input")),
        KeyBinding::new("down", ModalSelectNext, Some("ModalList && Input")),
    ]
}

#[cfg(test)]
mod tests {
    use gpui_kit::{Keystroke, Modifiers};

    use super::{
        SHORTCUT_SPECS, fixed_key_bindings, format_shortcut_display, keystroke_to_binding_string,
    };

    #[test]
    fn shortcut_action_ids_are_unique_snake_case() {
        let mut seen = std::collections::BTreeSet::new();
        for spec in SHORTCUT_SPECS {
            assert!(
                !spec.id.is_empty()
                    && spec
                        .id
                        .bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_'),
                "action id must be snake_case: {}",
                spec.id
            );
            assert!(
                seen.insert(spec.id),
                "duplicate shortcut action id: {}",
                spec.id
            );
        }
    }

    #[test]
    fn all_default_key_bindings_parse_cleanly() {
        let bindings = fixed_key_bindings();
        assert!(!bindings.is_empty());
        for spec in SHORTCUT_SPECS {
            if !spec.default_key.is_empty() {
                assert!(
                    Keystroke::parse(spec.default_key).is_ok(),
                    "invalid default keystroke for {}: {}",
                    spec.id,
                    spec.default_key
                );
            }
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn ctrl_v_pastes_in_the_agent_composer() -> Result<(), Box<dyn std::error::Error>> {
        use super::{AGENT_COMPOSER_CONTEXT, EDITOR_CONTEXT, Paste};
        use gpui_kit::{KeyContext, Keymap};

        let keymap = Keymap::new(fixed_key_bindings());
        let context = [
            KeyContext::parse(AGENT_COMPOSER_CONTEXT)?,
            KeyContext::parse(EDITOR_CONTEXT)?,
        ];
        let keys = [Keystroke::parse("ctrl-v")?];
        let (bindings, _) = keymap.bindings_for_input(&keys, &context);
        assert!(
            bindings
                .iter()
                .any(|binding| binding.action().partial_eq(&Paste))
        );
        let (bindings, _) = keymap.bindings_for_input(&keys, &[KeyContext::parse(EDITOR_CONTEXT)?]);
        assert!(bindings.is_empty());
        Ok(())
    }

    #[test]
    fn shortcut_display_and_capture_formatting_work_cleanly() {
        assert_eq!(format_shortcut_display("cmd-shift-p"), "⌘⇧P");
        assert_eq!(format_shortcut_display("alt-up"), "⌥↑");
        assert_eq!(format_shortcut_display("cmd--"), "⌘-");
        assert_eq!(format_shortcut_display(""), "Unbound");

        let ks = Keystroke {
            modifiers: Modifiers {
                platform: true,
                shift: true,
                ..Modifiers::none()
            },
            key: String::from("k"),
            key_char: None,
        };
        assert_eq!(
            keystroke_to_binding_string(&ks),
            Some(String::from("cmd-shift-k"))
        );

        let bare_mod = Keystroke {
            modifiers: Modifiers {
                platform: true,
                ..Modifiers::none()
            },
            key: String::from("platform"),
            key_char: None,
        };
        assert_eq!(keystroke_to_binding_string(&bare_mod), None);
    }
}
