//! Sidebar tab content. The Explorer (Files tab) is its own view, [`FilesView`], drawn from a
//! pushed [`ExplorerModel`], the Git tab (`crate::git_panel::GitPanelView`) from a pushed
//! model, the Outline is [`OutlineView`], drawn from a pushed [`OutlineSource`], and extension
//! panels render their own [`crate::extension_panel::ExtensionPanel`] directly; the other tabs
//! still render through the workspace.

mod drag_stack;
mod drag_stack_view;
mod explorer_model;
mod files_view;
mod indent;
mod outline_tree;
mod outline_view;
mod prompt_window;

pub(crate) use explorer_model::ExplorerModel;
pub(crate) use files_view::FilesView;
pub(crate) use outline_view::{OutlineSource, OutlineStatus, OutlineView};

pub(crate) use indent::depth_indent_rems;
use indent::indent_guide_rems;
pub(crate) use prompt_window::{reveal_scroll_top, tree_row_height};

use creso_kit::{Context, Div, ParentElement, Styled, div, px};

use crate::git_panel::SidebarTab;
use crate::workspace::CresoWorkspace;

/// Whether an explorer row should paint the accent.
///
/// The open editor file is always accented. Explicit selection (including
/// multi-select) is accented too. Callers must sync the sidebar selection when
/// switching tabs so a leftover single selection cannot mark a second file.
pub(crate) const fn explorer_row_has_accent(row_selected: bool, is_active_file: bool) -> bool {
    row_selected || is_active_file
}

impl CresoWorkspace {
    pub(crate) fn toggle_explorer_gitignore(&mut self, cx: &mut Context<'_, Self>) {
        self.config.explorer_respect_gitignore = !self.config.explorer_respect_gitignore;
        self.persist_config_async(cx);
        self.refresh_explorer_ignore_rules(cx);
        self.set_info(if self.config.explorer_respect_gitignore {
            tr!("explorer.sidebar.explorer_gitignore_on")
        } else {
            tr!("explorer.sidebar.explorer_gitignore_off_showing_ignored")
        });
        cx.notify();
    }

    /// The active tab's content, drawn by [`crate::workspace::sidebar::SidebarView`]'s body.
    pub(crate) fn render_sidebar_body(&self, cx: &Context<'_, Self>) -> Div {
        render_span!("render_sidebar");
        // The cached body slot does not stretch its content: fill it.
        let body = div().flex().flex_col().gap_2().size_full();
        match self.shown_sidebar_tab() {
            // Drawn by their own views, which do not read the workspace.
            SidebarTab::Files | SidebarTab::Git | SidebarTab::Outline => body,
            SidebarTab::Search => body.child(self.render_search_panel(cx)),
            SidebarTab::Projects => body.child(self.render_projects_panel(cx)),
            SidebarTab::Extensions => body.child(self.render_extensions_panel(cx)),
            SidebarTab::Extension
                if crate::workspace::extensions::views::active_extension_panel(self).is_some() =>
            {
                body
            }
            SidebarTab::Extension => body.child(
                crate::workspace::render_extension_view_panel(self, cx)
                    .unwrap_or_else(|| self.render_extension_panel(cx)),
            ),
        }
    }

    pub(crate) fn attach_indent_guides<E: ParentElement>(
        mut el: E,
        depth: usize,
        guide_color: creso_kit::Hsla,
    ) -> E {
        for level in 0..depth {
            el = el.child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(indent_guide_rems(level))
                    .w(px(1.0))
                    .bg(guide_color),
            );
        }
        el
    }
}

#[cfg(test)]
mod tests;
