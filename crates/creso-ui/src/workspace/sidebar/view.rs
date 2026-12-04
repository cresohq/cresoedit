//! The sidebar (Explorer, Git, Search, Projects, Extensions) as one retained view.
//!
//! Rendered inline, the sidebar was rebuilt whenever the workspace was dirty — on every keystroke
//! in an editor and every frame of scrolling the agent dock. As its own view it is rebuilt only
//! when the workspace notifies or an entity it read changes (its inputs, its own scrolling).

use gpui_kit::{AppContext as _, Context, Entity, IntoElement, Render, WeakEntity, Window, div};

use crate::workspace::CresoWorkspace;

pub(crate) struct SidebarView {
    workspace: WeakEntity<CresoWorkspace>,
}

impl SidebarView {
    pub(crate) fn create(cx: &mut Context<'_, CresoWorkspace>) -> Entity<Self> {
        let workspace = cx.weak_entity();
        cx.new(|_| Self { workspace })
    }
}

impl Render for SidebarView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        render_span!("SidebarView");
        let is_fullscreen = window.is_fullscreen();
        // Updating (not just reading) gives the render helpers the workspace context their
        // listeners need; it records the same dependency on the workspace as a read.
        self.workspace
            .update(cx, |ws, cx| {
                ws.render_sidebar(is_fullscreen, cx).into_any_element()
            })
            .unwrap_or_else(|_| div().into_any_element())
    }
}
