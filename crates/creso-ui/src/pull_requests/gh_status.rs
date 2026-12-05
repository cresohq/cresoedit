//! Cached `gh` install/sign-in state shared by the PR view, Creso Pilot, and Settings → Agents.

use creso_github::{GhStatus, detect_gh};
use gpui_kit::{App, Global, Task};

/// Last detected `gh` state; `None` until something checked.
#[derive(Default)]
pub(crate) struct SharedGhStatus {
    pub(crate) status: Option<GhStatus>,
}

impl Global for SharedGhStatus {}

impl SharedGhStatus {
    /// Cached status without detecting.
    pub(crate) fn cached(cx: &App) -> Option<&GhStatus> {
        cx.try_global::<Self>()?.status.as_ref()
    }

    /// Detects `gh` on the background executor and stores the result (only when it changed).
    pub(crate) fn refresh(cx: &App) -> Task<GhStatus> {
        let detect = cx.background_executor().spawn(async move { detect_gh() });
        cx.spawn(async move |cx| {
            let status = detect.await;
            let stored = status.clone();
            cx.update(|cx| {
                if Self::cached(cx) != Some(&stored) {
                    // Views that read the cache in `render` rebuild on this update.
                    cx.set_global(Self {
                        status: Some(stored),
                    });
                }
            });
            status
        })
    }
}
