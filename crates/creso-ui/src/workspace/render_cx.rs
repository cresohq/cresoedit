//! Render context for workspace UI drawn by child views.
//!
//! A child view such as a pane must not update `CresoWorkspace` while it draws. gpui-fast
//! counts that update as a write, and the next frame rebuilds the whole workspace (AGENTS.md
//! §3.2). The child reads the workspace and renders with a [`WorkspaceCx`], which builds
//! listeners from a weak handle, as `Context::listener` does.

use std::ops::Deref;

use gpui_kit::{App, Context, WeakEntity, Window};

use super::CresoWorkspace;

/// Read-only context for workspace render helpers: the app plus a handle for listeners.
pub(crate) struct WorkspaceCx<'a> {
    app: &'a App,
    workspace: WeakEntity<CresoWorkspace>,
}

impl<'a> WorkspaceCx<'a> {
    /// A context for a view that only read `workspace` while drawing.
    pub(crate) const fn new(app: &'a App, workspace: WeakEntity<CresoWorkspace>) -> Self {
        Self { app, workspace }
    }

    /// A weak handle on the workspace.
    pub(crate) fn weak_entity(&self) -> WeakEntity<CresoWorkspace> {
        self.workspace.clone()
    }

    /// Wraps `handler` so it updates the workspace when the event fires. It does nothing once
    /// the workspace is gone. Same behavior as `Context::listener`.
    pub(crate) fn listener<E: ?Sized>(
        &self,
        handler: impl Fn(&mut CresoWorkspace, &E, &mut Window, &mut Context<'_, CresoWorkspace>)
        + 'static,
    ) -> impl Fn(&E, &mut Window, &mut App) + 'static {
        weak_listener(self.workspace.clone(), handler)
    }
}

impl Deref for WorkspaceCx<'_> {
    type Target = App;

    fn deref(&self) -> &App {
        self.app
    }
}

/// Builds an event handler that updates the entity behind `target`, if it still exists.
fn weak_listener<T: 'static, E: ?Sized>(
    target: WeakEntity<T>,
    handler: impl Fn(&mut T, &E, &mut Window, &mut Context<'_, T>) + 'static,
) -> impl Fn(&E, &mut Window, &mut App) + 'static {
    move |event, window, cx| {
        let _ = target.update(cx, |entity, cx| handler(entity, event, window, cx));
    }
}

#[cfg(test)]
mod tests;
