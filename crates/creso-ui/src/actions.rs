//! Global actions, shortcut catalog, and dynamic macOS-first keybindings for CresoEdit.
//!
//! # Stable action IDs (frozen for 1.0)
//!
//! Keys in `config.toml` → `[keybindings]` are the [`ShortcutSpec::id`] strings from
//! [`SHORTCUT_SPECS`] (`snake_case`, e.g. `quick_open`, `toggle_agent_dock`). After 1.0 these IDs
//! must not be renamed silently; add a new ID and leave the old one as an alias if a rename is
//! ever required.

mod bindings;
mod shortcut_specs;

use std::collections::BTreeMap;
use std::rc::Rc;

use gpui_kit::{Action, App, KeyBinding, KeyBindingContextPredicate, NoAction};
use tracing::warn;

use self::bindings::fixed_key_bindings;
pub(crate) use self::bindings::{format_shortcut_display, keystroke_to_binding_string};
pub(crate) use self::shortcut_specs::{SHORTCUT_SPECS, ShortcutSpec};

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
    apply_customizable_keybindings(overrides, &overridden_default_keys(overrides), cx)
}

/// Default keys replaced by a user override. Some defaults (Add Cursor Above/Below) are also
/// bound by the editor component itself, so they must be disabled at startup the same way a live
/// rebinding disables them.
fn overridden_default_keys(overrides: &BTreeMap<String, String>) -> Vec<BoundShortcutKey> {
    SHORTCUT_SPECS
        .iter()
        .filter(|spec| {
            !spec.default_key.is_empty() && effective_shortcut(spec, overrides) != spec.default_key
        })
        .flat_map(|spec| {
            spec.contexts
                .iter()
                .map(|&ctx| (spec.default_key.to_owned(), ctx))
        })
        .collect()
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

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::{EDITOR_CONTEXT, overridden_default_keys};

    #[test]
    fn startup_disables_only_overridden_defaults() {
        assert_eq!(overridden_default_keys(&BTreeMap::new()), Vec::new());

        let mut overrides = BTreeMap::new();
        overrides.insert(
            String::from("add_cursor_above"),
            String::from("ctrl-shift-up"),
        );
        overrides.insert(String::from("add_cursor_below"), String::new());
        overrides.insert(String::from("save_file"), String::from(" cmd-s "));
        assert_eq!(
            overridden_default_keys(&overrides),
            vec![
                (String::from("cmd-alt-up"), Some(EDITOR_CONTEXT)),
                (String::from("cmd-alt-down"), Some(EDITOR_CONTEXT)),
            ]
        );
    }
}
