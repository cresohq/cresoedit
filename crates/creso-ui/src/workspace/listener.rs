//! Event listeners that update the workspace from a view with its own entity.

use creso_kit::{App, Context, WeakEntity, Window};

use super::CresoWorkspace;

/// A listener that runs `handler` on `workspace`, as `Context::listener` does for a view itself.
/// It does nothing once the workspace is gone.
pub(crate) fn workspace_listener<E: ?Sized>(
    workspace: &WeakEntity<CresoWorkspace>,
    handler: impl Fn(&mut CresoWorkspace, &E, &mut Window, &mut Context<'_, CresoWorkspace>) + 'static,
) -> impl Fn(&E, &mut Window, &mut App) + 'static {
    let workspace = workspace.clone();
    move |event, window, cx| {
        let _ = workspace.update(cx, |ws, cx| handler(ws, event, window, cx));
    }
}
