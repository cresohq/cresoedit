//! Sidebar and Explorer interactions: selection, file operations, context menus, and history.

use super::{CresoWorkspace, SidebarUndoOp};
use crate::app_state;
use creso_core::SidebarPosition;
use gpui_kit::Context;
use std::path::Path;

mod chrome;
mod context_menu;
mod crud;
mod selection;
mod undo;
mod view;

pub(crate) use selection::sidebar_drop_destination;
pub(crate) use view::SidebarView;

mod clipboard;
mod prompt_placement;

pub(crate) use prompt_placement::inline_prompt_placement;

impl CresoWorkspace {
    pub(crate) fn set_sidebar_position(
        &mut self,
        position: SidebarPosition,
        cx: &mut Context<'_, Self>,
    ) {
        self.config.sidebar_position = position;
        self.persist_config_async(cx);
        self.set_info(match position {
            SidebarPosition::Right => "Sidebar position: Right",
            SidebarPosition::Left => "Sidebar position: Left",
        });
        cx.notify();
    }
    pub(crate) fn toggle_sidebar_position(&mut self, cx: &mut Context<'_, Self>) {
        let next = self.config.toggle_sidebar_position();
        self.persist_config_async(cx);
        self.set_info(match next {
            SidebarPosition::Right => "Sidebar position: Right",
            SidebarPosition::Left => "Sidebar position: Left",
        });
        cx.notify();
    }

    pub(crate) fn toggle_sidebar(&mut self, cx: &mut Context<'_, Self>) {
        self.config.sidebar_visible = !self.config.sidebar_visible;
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
            self.set_info("Removed project from Project Manager");
            cx.notify();
        }
    }
}

#[cfg(test)]
mod tests;
