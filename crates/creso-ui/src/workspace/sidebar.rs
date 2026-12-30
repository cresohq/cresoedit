//! Sidebar and Explorer interactions: selection, file operations, context menus, and history.

use super::{CresoWorkspace, SidebarUndoOp, focus_fallback};
use crate::actions::ToggleOutlinePanel;
use crate::app_state;
use crate::git_panel::SidebarTab;
use crate::sidebar::{OutlineSource, OutlineStatus};
use creso_core::{DocumentId, SidebarPosition};
use creso_kit::{Context, Window};
use std::path::Path;

mod batch;
mod chrome;
mod context_menu;
mod crud;
mod delete_guard;
mod selection;
mod undo;
mod view;

pub(crate) use selection::sidebar_drop_destination;
pub(crate) use view::SidebarView;

mod clipboard;
mod prompt_placement;

pub(crate) use prompt_placement::{InlinePromptPlacement, inline_prompt_placement};

/// What toggling a sidebar panel (`Projects`, `Git`, `Outline`) should do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::workspace) enum SidebarToggleAction {
    /// The target tab is already visible: switch back to the Files tab.
    ShowFiles,
    /// The sidebar is hidden or on another tab: reveal the sidebar and open the target tab.
    OpenTarget,
}

/// Pure decision for sidebar panel toggles shared by Projects, Git, and Outline shortcuts.
#[must_use]
pub(in crate::workspace) fn sidebar_panel_toggle_action(
    sidebar_visible: bool,
    active_tab: SidebarTab,
    target: SidebarTab,
) -> SidebarToggleAction {
    if sidebar_visible && active_tab == target {
        SidebarToggleAction::ShowFiles
    } else {
        SidebarToggleAction::OpenTarget
    }
}

impl CresoWorkspace {
    pub(crate) fn set_sidebar_position(
        &mut self,
        position: SidebarPosition,
        cx: &mut Context<'_, Self>,
    ) {
        self.config.sidebar_position = position;
        self.persist_config_async(cx);
        self.set_info(match position {
            SidebarPosition::Right => tr!("explorer.sidebar.sidebar_position_right"),
            SidebarPosition::Left => tr!("explorer.sidebar.sidebar_position_left"),
        });
        cx.notify();
    }
    pub(crate) fn toggle_sidebar_position(&mut self, cx: &mut Context<'_, Self>) {
        let next = self.config.toggle_sidebar_position();
        self.persist_config_async(cx);
        self.set_info(match next {
            SidebarPosition::Right => tr!("explorer.sidebar.sidebar_position_right"),
            SidebarPosition::Left => tr!("explorer.sidebar.sidebar_position_left"),
        });
        cx.notify();
    }

    /// The tab the sidebar shows. A window without files has only the project list, whatever
    /// else picked a tab.
    pub(crate) const fn shown_sidebar_tab(&self) -> SidebarTab {
        if self.is_away() {
            SidebarTab::Projects
        } else {
            self.sidebar_tab
        }
    }

    /// Whether the focused element of the last drawn frame is inside the sidebar.
    pub(crate) fn sidebar_has_focus(window: &Window) -> bool {
        window
            .context_stack()
            .iter()
            .any(|context| context.contains(focus_fallback::SIDEBAR_CONTEXT))
    }

    pub(crate) fn toggle_sidebar(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let hiding = self.config.sidebar_visible;
        self.config.sidebar_visible = !hiding;
        if hiding {
            // A hidden field cannot receive keys: hand the focus to the editor (#94).
            let target = focus_fallback::after_hiding_panel(Self::sidebar_has_focus(window));
            self.move_focus(target, window, cx);
        }
        self.persist_config_async(cx);
        cx.notify();
    }
    pub(crate) fn toggle_project_pin(root_path: &Path, cx: &mut Context<'_, Self>) {
        if app_state::toggle_project_pin(root_path, cx) {
            cx.notify();
        }
    }

    pub(crate) fn remove_saved_project(&mut self, root_path: &Path, cx: &mut Context<'_, Self>) {
        if app_state::remove_saved_project(root_path, cx) {
            self.set_info(tr!("explorer.sidebar.removed_project_from_project_manager"));
            cx.notify();
        }
    }

    // --- Outline tab ---

    /// Shows the Outline tab. The editor keeps keyboard focus. Does nothing while the
    /// "Outline in sidebar" setting is off.
    pub(crate) fn open_outline_panel(&mut self, _window: &mut Window, cx: &mut Context<'_, Self>) {
        if !self.config.outline_sidebar {
            return;
        }
        self.config.sidebar_visible = true;
        self.sidebar_tab = SidebarTab::Outline;
        cx.notify();
    }

    pub(in crate::workspace) fn on_toggle_outline_panel(
        &mut self,
        _: &ToggleOutlinePanel,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        match sidebar_panel_toggle_action(
            self.config.sidebar_visible,
            self.sidebar_tab,
            SidebarTab::Outline,
        ) {
            SidebarToggleAction::ShowFiles => {
                self.sidebar_tab = SidebarTab::Files;
                cx.notify();
            }
            SidebarToggleAction::OpenTarget => {
                self.open_outline_panel(window, cx);
            }
        }
    }

    /// Turns the sidebar's Outline tab on or off ("Outline in sidebar").
    pub(crate) fn set_outline_sidebar(&mut self, enabled: bool, cx: &mut Context<'_, Self>) {
        self.config.outline_sidebar = enabled;
        self.apply_outline_sidebar_setting();
        self.persist_switch(
            enabled,
            tr!("explorer.sidebar.outline_in_sidebar_on"),
            tr!("explorer.sidebar.outline_in_sidebar_off"),
            cx,
        );
    }

    /// Leaves the Outline for Files when the setting is off, also when another window or an
    /// edited `config.toml` turned it off.
    pub(in crate::workspace) const fn apply_outline_sidebar_setting(&mut self) {
        self.sidebar_tab = self.sidebar_tab.available(self.config.outline_sidebar);
    }

    /// What the Outline shows for the active tab. Cheap: shares the editor's cached symbols.
    pub(in crate::workspace) fn outline_source(&self, cx: &Context<'_, Self>) -> OutlineSource {
        let doc_id = self.active_focused_doc_id();
        let slot = doc_id.and_then(|id| self.editors.get(&id));
        let text_len = slot.map_or(0, |slot| slot.state.read(cx).text().len());
        OutlineSource {
            doc_id: slot.and(doc_id),
            editor: slot.map(|slot| slot.state.clone()),
            symbols: slot.map_or_else(
                || std::sync::Arc::from([]),
                |slot| slot.cached_symbols.clone(),
            ),
            status: OutlineStatus::new(
                self.config.symbol_navigation,
                slot.is_some(),
                text_len,
                creso_core::MAX_SYMBOL_NAVIGATION_BYTES,
            ),
        }
    }

    /// Moves the caret of `doc_id` to a symbol picked in the Outline and focuses the editor.
    /// Ignored when another tab became active in the meantime.
    pub(crate) fn jump_to_outline_symbol(
        &mut self,
        doc_id: DocumentId,
        line: usize,
        column: usize,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if self.active_focused_doc_id() == Some(doc_id) {
            self.jump_to_line_in_active_editor(line, column, window, cx);
        }
    }
}

#[cfg(test)]
mod tests;
