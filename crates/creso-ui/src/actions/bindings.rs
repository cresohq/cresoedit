//! Fixed, non-customizable bindings: the ones every style shares and the ones that depend on the
//! [`KeyStyle`] (anything on the main modifier, plus each platform's own extras). Keys of the
//! customizable actions, also their second keys, are their default keys in the catalog instead.

use creso_core::KeymapPreset;
use gpui_kit::base::input::{
    Copy, Cut, DeleteToBeginningOfLine, DeleteToEndOfLine, DeleteToNextWordEnd,
    DeleteToPreviousWordStart, Indent, MoveEnd, MoveHome, MoveToEnd, MoveToNextWord,
    MoveToPreviousWord, MoveToStart, Outdent, SelectAll, SelectToEnd, SelectToStart,
    ToggleCodeActions,
};
use gpui_kit::component::input::{
    Paste, Redo, SelectToEndOfLine, SelectToNextWordEnd, SelectToPreviousWordStart,
    SelectToStartOfLine, Undo,
};
use gpui_kit::{Action, KeyBinding, NoAction};

use super::style::KeyStyle;
use super::{
    CloseFileFind, CycleFindField, DismissModal, EDITOR_CONTEXT, MODAL_LIST_CONTEXT,
    MinimizeWindow, ModalSelectNext, ModalSelectPrev, PROJECT_SEARCH_CONTEXT, Quit,
    SIDEBAR_TREE_CONTEXT, SidebarExtendNext, SidebarExtendPrev, SidebarSelectNext,
    SidebarSelectPrev, TERMINAL_CONTEXT, TerminalSendBackTab, TerminalSendTab, ToggleFullscreen,
    ToggleSearchMatchCase, ToggleSearchRegex, ToggleSearchWholeWord,
};
use crate::workspace::hex_view::{
    HEX_CONTEXT, HexBackspace, HexDelete, HexDown, HexEnd, HexEscape, HexFind, HexGoTo, HexLeft,
    HexPageDown, HexPageUp, HexRedo, HexRight, HexRowEnd, HexRowStart, HexSelectAll, HexSelectDown,
    HexSelectEnd, HexSelectLeft, HexSelectPageDown, HexSelectPageUp, HexSelectRight,
    HexSelectRowEnd, HexSelectRowStart, HexSelectStart, HexSelectUp, HexStart, HexSwitchPane,
    HexToggleInsert, HexUndo, HexUp,
};
use crate::workspace::pdf_view::{
    PDF_CONTEXT, PdfCopy, PdfDelete, PdfEscape, PdfFind, PdfFirstPage, PdfHighlight, PdfLastPage,
    PdfPageDown, PdfPageUp, PdfRedo, PdfSelectAll, PdfUndo,
};
use crate::workspace::video_view::{
    VIDEO_CONTEXT, VideoSeekBack, VideoSeekForward, VideoToggleMute, VideoTogglePlay,
};

/// Selectable text outside inputs (Markdown, chat messages).
const TEXT_VIEW_CONTEXT: &str = "TextView";
/// The find bar of text tabs, next to its `FileFind` context (which the PDF find bar shares).
const TEXT_FIND_CONTEXT: &str = "TextFind";

/// A fixed binding whose keystroke is written with `secondary-` and resolved for a style when it
/// is registered (see [`super::style::resolve_binding`]).
pub(super) struct StyledBinding {
    pub(super) key: &'static str,
    pub(super) context: Option<&'static str>,
    pub(super) action: Box<dyn Action>,
}

pub(super) fn styled(
    key: &'static str,
    action: impl Action,
    context: Option<&'static str>,
) -> StyledBinding {
    StyledBinding {
        key,
        context,
        action: Box::new(action),
    }
}

/// Bindings without the main modifier: the same keystrokes in every style, registered once.
pub(super) fn plain_key_bindings() -> Vec<KeyBinding> {
    let pdf = Some(PDF_CONTEXT);
    let video = Some(VIDEO_CONTEXT);
    let mut bindings = vec![
        // Modal & Find navigation
        KeyBinding::new("escape", DismissModal, None),
        KeyBinding::new("escape", CloseFileFind, Some("FileFind")),
        KeyBinding::new("escape", CloseFileFind, Some("FileFind && Input")),
        KeyBinding::new("tab", CycleFindField, Some("FileFind && Input")),
        KeyBinding::new("shift-tab", CycleFindField, Some("FileFind && Input")),
        // Reinforced word selection (Option on macOS, Alt on Linux)
        KeyBinding::new(
            "shift-alt-left",
            SelectToPreviousWordStart,
            Some(EDITOR_CONTEXT),
        ),
        KeyBinding::new("shift-alt-right", SelectToNextWordEnd, Some(EDITOR_CONTEXT)),
        // Sidebar navigation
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
        // Focused PDF tab
        KeyBinding::new("delete", PdfDelete, pdf),
        KeyBinding::new("backspace", PdfDelete, pdf),
        KeyBinding::new("escape", PdfEscape, pdf),
        KeyBinding::new("pageup", PdfPageUp, pdf),
        KeyBinding::new("pagedown", PdfPageDown, pdf),
        KeyBinding::new("home", PdfFirstPage, pdf),
        KeyBinding::new("end", PdfLastPage, pdf),
        // Focused video tab
        KeyBinding::new("space", VideoTogglePlay, video),
        KeyBinding::new("k", VideoTogglePlay, video),
        KeyBinding::new("left", VideoSeekBack, video),
        KeyBinding::new("right", VideoSeekForward, video),
        KeyBinding::new("m", VideoToggleMute, video),
    ];
    bindings.extend(hex_plain_bindings());
    bindings.extend(super::table_bindings::plain_bindings());
    bindings
}

/// Keys of a focused hex tab without the main modifier.
fn hex_plain_bindings() -> [KeyBinding; 21] {
    let hex = Some(HEX_CONTEXT);
    [
        KeyBinding::new("left", HexLeft, hex),
        KeyBinding::new("right", HexRight, hex),
        KeyBinding::new("up", HexUp, hex),
        KeyBinding::new("down", HexDown, hex),
        KeyBinding::new("shift-left", HexSelectLeft, hex),
        KeyBinding::new("shift-right", HexSelectRight, hex),
        KeyBinding::new("shift-up", HexSelectUp, hex),
        KeyBinding::new("shift-down", HexSelectDown, hex),
        KeyBinding::new("pageup", HexPageUp, hex),
        KeyBinding::new("pagedown", HexPageDown, hex),
        KeyBinding::new("shift-pageup", HexSelectPageUp, hex),
        KeyBinding::new("shift-pagedown", HexSelectPageDown, hex),
        KeyBinding::new("home", HexRowStart, hex),
        KeyBinding::new("end", HexRowEnd, hex),
        KeyBinding::new("shift-home", HexSelectRowStart, hex),
        KeyBinding::new("shift-end", HexSelectRowEnd, hex),
        KeyBinding::new("tab", HexSwitchPane, hex),
        KeyBinding::new("backspace", HexBackspace, hex),
        KeyBinding::new("delete", HexDelete, hex),
        KeyBinding::new("escape", HexEscape, hex),
        KeyBinding::new("insert", HexToggleInsert, hex),
    ]
}

/// Keys of a focused hex tab on the main modifier.
fn hex_styled_bindings() -> [StyledBinding; 9] {
    let hex = Some(HEX_CONTEXT);
    [
        styled("secondary-up", HexStart, hex),
        styled("secondary-down", HexEnd, hex),
        styled("secondary-shift-up", HexSelectStart, hex),
        styled("secondary-shift-down", HexSelectEnd, hex),
        styled("secondary-a", HexSelectAll, hex),
        styled("secondary-z", HexUndo, hex),
        styled("secondary-shift-z", HexRedo, hex),
        styled("secondary-f", HexFind, hex),
        styled("secondary-g", HexGoTo, hex),
    ]
}

/// Bindings that depend on the style: everything on the main modifier, then the extras of the
/// style's platform conventions and of the keymap preset.
pub(super) fn styled_key_bindings(style: KeyStyle, preset: KeymapPreset) -> Vec<StyledBinding> {
    let editor = Some(EDITOR_CONTEXT);
    let sidebar = Some(SIDEBAR_TREE_CONTEXT);
    let pdf = Some(PDF_CONTEXT);
    let mut bindings = vec![
        // Reinforced editor history bindings
        styled("secondary-z", Undo, editor),
        styled("secondary-shift-z", Redo, editor),
        // Plain-text paste (agent composer skips attachments when Shift is held)
        styled("secondary-shift-v", Paste, editor),
        styled("ctrl-shift-v", Paste, editor),
        // Sidebar history bindings
        styled("secondary-z", Undo, sidebar),
        styled("secondary-shift-z", Redo, sidebar),
        // Focused PDF tab (find, copy, page tools, navigation)
        styled("secondary-c", PdfCopy, pdf),
        styled("secondary-a", PdfSelectAll, pdf),
        styled("secondary-f", PdfFind, pdf),
        styled("secondary-z", PdfUndo, pdf),
        styled("secondary-shift-z", PdfRedo, pdf),
        styled("secondary-shift-h", PdfHighlight, pdf),
        styled("secondary-up", PdfFirstPage, pdf),
        styled("secondary-down", PdfLastPage, pdf),
    ];
    bindings.extend(hex_styled_bindings());
    bindings.extend(super::table_bindings::styled_bindings(style, preset));
    match style {
        KeyStyle::Mac => bindings.extend(mac_layout_bindings()),
        KeyStyle::LinuxSuper => {
            bindings.extend(mac_layout_bindings());
            bindings.extend(mac_editing_bindings());
            bindings.push(styled("f11", ToggleFullscreen, None));
        }
        KeyStyle::LinuxCtrl => bindings.extend([
            styled("ctrl-q", Quit, None),
            styled("f11", ToggleFullscreen, None),
            // The terminal's own copy and paste keys: no shortcut may take them there.
            styled("ctrl-shift-c", NoAction, Some(TERMINAL_CONTEXT)),
            styled("ctrl-shift-v", NoAction, Some(TERMINAL_CONTEXT)),
        ]),
    }
    // Emacs-style paste that macOS text fields offer everywhere. The Emacs preset puts Page
    // Down on Ctrl+V in every input instead.
    if cfg!(target_os = "macos") && preset != KeymapPreset::Emacs {
        bindings.push(styled("ctrl-v", Paste, Some("AgentComposer > Input")));
    }
    if preset == KeymapPreset::Emacs {
        bindings.extend(emacs_editing_bindings(style));
    }
    bindings
}

/// Fixed text-editing keys of the Emacs preset. On Linux the input component cuts on `Ctrl+X`,
/// which has to start the `C-x` chords instead. With the Linux Ctrl shortcuts, cut, copy,
/// paste, and select all move to Emacs's keys for them (`C-w`, `M-w`, `C-y`, `C-x h`); the
/// macOS layout keeps them on Cmd or Super.
fn emacs_editing_bindings(style: KeyStyle) -> Vec<StyledBinding> {
    let editor = Some(EDITOR_CONTEXT);
    let mut bindings = Vec::new();
    if style != KeyStyle::Mac {
        bindings.push(styled("ctrl-x", NoAction, editor));
    }
    if style == KeyStyle::LinuxCtrl {
        bindings.extend([
            styled("ctrl-w", Cut, editor),
            styled("alt-w", Copy, editor),
            styled("ctrl-y", Paste, editor),
            styled("ctrl-x h", SelectAll, editor),
        ]);
    }
    bindings
}

/// The Match case, Regex, and Whole word toggles of Find in File and Project Search.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SearchToggle {
    MatchCase,
    Regex,
    WholeWord,
}

impl SearchToggle {
    const ALL: [Self; 3] = [Self::MatchCase, Self::Regex, Self::WholeWord];

    /// The toggle's key under `style`, VS Code's: `⌥⌘C` / `⌥⌘R` / `⌥⌘W` in the macOS layout,
    /// `Alt+C` / `Alt+R` / `Alt+W` with the Linux Ctrl shortcuts.
    const fn key(self, style: KeyStyle) -> &'static str {
        match (self, style) {
            (Self::MatchCase, KeyStyle::LinuxCtrl) => "alt-c",
            (Self::Regex, KeyStyle::LinuxCtrl) => "alt-r",
            (Self::WholeWord, KeyStyle::LinuxCtrl) => "alt-w",
            (Self::MatchCase, _) => "alt-secondary-c",
            (Self::Regex, _) => "alt-secondary-r",
            (Self::WholeWord, _) => "alt-secondary-w",
        }
    }

    const fn label(self) -> &'static str {
        match self {
            Self::MatchCase => "Match case",
            Self::Regex => "Use regular expression",
            Self::WholeWord => "Match whole word",
        }
    }

    /// Tooltip of the toggle button with the key in effect, e.g. `Match case (⌥⌘C)`.
    pub(crate) fn tooltip(self) -> String {
        let style = KeyStyle::current();
        format!(
            "{} ({})",
            self.label(),
            super::format_binding(self.key(style), style)
        )
    }

    fn action(self) -> Box<dyn Action> {
        match self {
            Self::MatchCase => Box::new(ToggleSearchMatchCase),
            Self::Regex => Box::new(ToggleSearchRegex),
            Self::WholeWord => Box::new(ToggleSearchWholeWord),
        }
    }
}

/// The search toggles in the find bar and the Project Search panel, also while one of their
/// fields has focus. They are bound after the customizable shortcuts, so inside those fields they
/// win over a shortcut on the same key (`⌥⌘R` is Run Task elsewhere). Regex and Whole word only
/// exist in the find bar of text tabs (`TextFind`), not in the one of PDF tabs.
pub(super) fn search_toggle_bindings(style: KeyStyle) -> Vec<StyledBinding> {
    SearchToggle::ALL
        .into_iter()
        .flat_map(|toggle| {
            let find_bar = match toggle {
                SearchToggle::MatchCase => ["FileFind", "FileFind > Input"],
                SearchToggle::Regex | SearchToggle::WholeWord => {
                    [TEXT_FIND_CONTEXT, "TextFind > Input"]
                }
            };
            let project = [PROJECT_SEARCH_CONTEXT, "ProjectSearch > Input"];
            find_bar
                .into_iter()
                .chain(project)
                .map(move |context| StyledBinding {
                    key: toggle.key(style),
                    context: Some(context),
                    action: toggle.action(),
                })
        })
        .collect()
}

/// Application and window shortcuts of the macOS layout (Cmd on a Mac, Super on Linux).
fn mac_layout_bindings() -> Vec<StyledBinding> {
    let editor = Some(EDITOR_CONTEXT);
    vec![
        // Application & Window controls
        styled("secondary-q", Quit, None),
        styled("secondary-m", MinimizeWindow, None),
        styled("ctrl-secondary-f", ToggleFullscreen, None),
        // Reinforced macOS editor selection bindings
        styled("shift-secondary-left", SelectToStartOfLine, editor),
        styled("shift-secondary-right", SelectToEndOfLine, editor),
    ]
}

/// The macOS text-editing keys of the editor component. The component registers them only on
/// macOS, so the macOS layout on Linux adds them here with Super in the role of Cmd. The
/// component's own Ctrl bindings stay active next to them.
fn mac_editing_bindings() -> Vec<StyledBinding> {
    let editor = Some(EDITOR_CONTEXT);
    let text = Some(TEXT_VIEW_CONTEXT);
    vec![
        styled("secondary-a", SelectAll, editor),
        styled("secondary-c", Copy, editor),
        styled("secondary-x", Cut, editor),
        styled("secondary-v", Paste, editor),
        styled("secondary-left", MoveHome, editor),
        styled("secondary-right", MoveEnd, editor),
        styled("secondary-up", MoveToStart, editor),
        styled("secondary-down", MoveToEnd, editor),
        styled("secondary-shift-up", SelectToStart, editor),
        styled("secondary-shift-down", SelectToEnd, editor),
        styled("alt-left", MoveToPreviousWord, editor),
        styled("alt-right", MoveToNextWord, editor),
        styled("secondary-backspace", DeleteToBeginningOfLine, editor),
        styled("secondary-delete", DeleteToEndOfLine, editor),
        styled("alt-backspace", DeleteToPreviousWordStart, editor),
        styled("alt-delete", DeleteToNextWordEnd, editor),
        styled("secondary-]", Indent, editor),
        styled("secondary-[", Outdent, editor),
        styled("secondary-.", ToggleCodeActions, editor),
        styled("secondary-c", Copy, text),
        styled("secondary-a", SelectAll, text),
    ]
}

#[cfg(test)]
mod tests;
