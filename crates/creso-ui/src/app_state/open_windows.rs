//! Reaching the workspaces of the open windows from code that has no window of its own.

use std::collections::HashSet;

use creso_kit::{AnyWindowHandle, App, Context, WeakEntity, Window};

use super::{AppState, TrackedWindow};
use crate::workspace::CresoWorkspace;

/// An open window and its workspace.
#[derive(Clone)]
pub(crate) struct OpenWindow {
    pub(crate) handle: AnyWindowHandle,
    pub(crate) workspace: WeakEntity<CresoWorkspace>,
}

impl From<&TrackedWindow> for OpenWindow {
    fn from(tracked: &TrackedWindow) -> Self {
        Self {
            handle: tracked.handle,
            workspace: tracked.workspace.clone(),
        }
    }
}

impl OpenWindow {
    /// Runs `apply` in the window. `None` when the window is closed or being updated already.
    pub(crate) fn update<R>(
        &self,
        cx: &mut App,
        apply: impl FnOnce(&mut CresoWorkspace, &mut Window, &mut Context<'_, CresoWorkspace>) -> R,
    ) -> Option<R> {
        self.handle
            .update(cx, |_, window, cx| {
                self.workspace
                    .update(cx, |ws, cx| apply(ws, window, cx))
                    .ok()
            })
            .ok()
            .flatten()
    }
}

/// Every open window; none while the app state is not set up.
pub(crate) fn open_windows(cx: &App) -> Vec<OpenWindow> {
    open_windows_where(cx, |_| true)
}

/// The open windows `wanted` accepts.
pub(crate) fn open_windows_where(
    cx: &App,
    wanted: impl Fn(&TrackedWindow) -> bool,
) -> Vec<OpenWindow> {
    cx.try_global::<AppState>().map_or_default(|state| {
        state
            .windows
            .iter()
            .filter(|tracked| wanted(tracked))
            .map(OpenWindow::from)
            .collect()
    })
}

/// The open windows with one of the window ids `ids`.
pub(crate) fn open_windows_with_ids(cx: &App, ids: &HashSet<u64>) -> Vec<OpenWindow> {
    open_windows_where(cx, |tracked| ids.contains(&tracked.window_id.as_u64()))
}

/// Redraws every open window.
pub(crate) fn notify_open_windows(cx: &mut App) {
    for window in open_windows(cx) {
        window.update(cx, |_, _, cx| cx.notify());
    }
}
