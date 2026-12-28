//! Cached GitHub CLI installation and sign-in state for the desktop UI.

use creso_github::{GhStatus, detect_gh};
use creso_kit::{App, Global, Task};

/// Last detected `gh` state; `None` until something checked.
#[derive(Debug, Default)]
pub struct SharedGhStatus {
    pub status: Option<GhStatus>,
}

impl Global for SharedGhStatus {}

impl SharedGhStatus {
    /// Cached status without detecting.
    pub fn cached(cx: &App) -> Option<&GhStatus> {
        cx.try_global::<Self>()?.status.as_ref()
    }

    /// Detects `gh` on the background executor and stores the result (only when it changed).
    pub fn refresh(cx: &App) -> Task<GhStatus> {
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
