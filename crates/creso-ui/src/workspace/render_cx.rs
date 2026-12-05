//! Read-only render context for views that draw workspace state without updating the workspace.
//!
//! A retained view that renders through `workspace.update(..)` writes the workspace while the
//! window draws. `gpui-fast` then rebuilds every other view that read the workspace in that frame
//! (AGENTS.md §3.2), so typing in one editor pane rebuilt the other pane as well. [`RenderCx`]
//! offers the parts of `Context<CresoWorkspace>` that render helpers need — the app, the
//! workspace handle, and listeners — on top of a plain read.

use std::ops::Deref;

use gpui_kit::{App, Context, WeakEntity, Window};

use super::CresoWorkspace;

/// The app plus a weak workspace handle, for render helpers that build workspace listeners.
pub(crate) struct RenderCx<'a> {
    app: &'a App,
    workspace: WeakEntity<CresoWorkspace>,
}

impl<'a> RenderCx<'a> {
    /// A render context for drawing `workspace` from another view's render.
    pub(crate) const fn new(app: &'a App, workspace: WeakEntity<CresoWorkspace>) -> Self {
        Self { app, workspace }
    }

    /// The workspace, as `Context::weak_entity` returns it.
    pub(crate) fn weak_entity(&self) -> WeakEntity<CresoWorkspace> {
        self.workspace.clone()
    }

    /// A listener that updates the workspace, as `Context::listener` builds it.
    pub(crate) fn listener<E: ?Sized>(
        &self,
        listener: impl Fn(&mut CresoWorkspace, &E, &mut Window, &mut Context<'_, CresoWorkspace>)
        + 'static,
    ) -> impl Fn(&E, &mut Window, &mut App) + 'static {
        let workspace = self.workspace.clone();
        move |event: &E, window: &mut Window, cx: &mut App| {
            let _ = workspace.update(cx, |this, cx| listener(this, event, window, cx));
        }
    }
}

impl Deref for RenderCx<'_> {
    type Target = App;

    fn deref(&self) -> &App {
        self.app
    }
}
