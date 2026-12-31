//! What the sidebar's frame and tab switcher show, pushed to [`super::SidebarView`].
//!
//! The frame reads only this model, so a workspace notification that changes none of it (a status
//! message, a Git refresh with the same change count) leaves the frame alone. The active tab's
//! body is its own view.

use creso_core::SidebarPosition;
use creso_extensions::{Extension, ExtensionIcon};

use crate::git_panel::SidebarTab;
use crate::workspace::CresoWorkspace;

/// The sidebar's frame and tab switcher.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct SidebarChrome {
    pub(super) tab: SidebarTab,
    /// Whether there is a switcher. A window without files has only its project list.
    pub(super) switcher: bool,
    pub(super) position: SidebarPosition,
    /// Width in pixels at the window's interface zoom.
    pub(super) width: f32,
    pub(super) git_changes: usize,
    pub(super) extension_updates: usize,
    /// Whether the switcher has an Outline button ("Outline in sidebar").
    pub(super) outline: bool,
    /// One switcher button per extension that contributes a sidebar panel.
    pub(super) extensions: Vec<ExtensionButton>,
}

/// A switcher button for an extension's sidebar panel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ExtensionButton {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) icon: ExtensionIcon,
    pub(super) selected: bool,
}

impl SidebarChrome {
    pub(super) fn from_workspace(ws: &CresoWorkspace) -> Self {
        let chrome = Self::new(
            ws.shown_sidebar_tab(),
            ws.config.sidebar_position,
            ws.config.sidebar_width * ws.config.ui_scale,
            ws.total_git_changes(),
            ws.config.outline_sidebar,
            ws.extensions.panel_extensions(),
            ws.extensions.active_id(),
        )
        .with_tree_views(ws);
        Self {
            switcher: !ws.is_away(),
            extension_updates: crate::workspace::extensions::update_count(ws),
            ..chrome
        }
    }

    /// Adds one switcher button per tree view that applies in this window.
    fn with_tree_views(mut self, ws: &CresoWorkspace) -> Self {
        let active = ws.extensions.views.active_tree.as_ref();
        self.extensions
            .extend(
                ws.extensions
                    .views
                    .tree_buttons()
                    .iter()
                    .map(|button| ExtensionButton {
                        id: button.key.button_id(),
                        name: button.title.clone(),
                        icon: ExtensionIcon::Puzzle,
                        selected: self.tab == SidebarTab::Extension && active == Some(&button.key),
                    }),
            );
        self
    }

    fn new<'a>(
        tab: SidebarTab,
        position: SidebarPosition,
        width: f32,
        git_changes: usize,
        outline: bool,
        extensions: impl Iterator<Item = &'a Extension>,
        active_extension: Option<&str>,
    ) -> Self {
        let extensions = extensions
            .map(|extension| ExtensionButton {
                id: extension.id.clone(),
                name: extension.name.clone(),
                icon: extension.icon,
                selected: tab == SidebarTab::Extension
                    && active_extension == Some(extension.id.as_str()),
            })
            .collect();
        Self {
            tab,
            switcher: true,
            extension_updates: 0,
            position,
            width,
            git_changes,
            outline,
            extensions,
        }
    }

    /// The tooltip of the Source Control tab.
    pub(super) fn git_tab_label(&self) -> String {
        tr_n!("explorer.chrome.source_control_changes", self.git_changes)
    }
}

#[cfg(test)]
mod tests {
    use super::SidebarChrome;
    use crate::git_panel::SidebarTab;
    use creso_core::SidebarPosition;

    fn chrome(tab: SidebarTab, git_changes: usize) -> SidebarChrome {
        SidebarChrome::new(
            tab,
            SidebarPosition::Left,
            240.0,
            git_changes,
            true,
            std::iter::empty(),
            None,
        )
    }

    #[test]
    fn git_tab_label_counts_changes() {
        assert_eq!(
            chrome(SidebarTab::Files, 1).git_tab_label(),
            "Source Control (1 change)"
        );
        assert_eq!(
            chrome(SidebarTab::Files, 3).git_tab_label(),
            "Source Control (3 changes)"
        );
    }

    #[test]
    fn equal_state_gives_equal_models() {
        assert_eq!(chrome(SidebarTab::Git, 2), chrome(SidebarTab::Git, 2));
        assert_ne!(chrome(SidebarTab::Git, 2), chrome(SidebarTab::Files, 2));
        assert_ne!(chrome(SidebarTab::Git, 2), chrome(SidebarTab::Git, 3));
        let mut without_outline = chrome(SidebarTab::Git, 2);
        without_outline.outline = false;
        assert_ne!(chrome(SidebarTab::Git, 2), without_outline);
    }
}
