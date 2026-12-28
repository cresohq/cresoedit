//! Keeps the extension inventory of every window current.
//!
//! Installing, updating, disabling or removing an extension in one window raises
//! [`AddonsRevision`]; the other windows read the inventory again, so a disabled extension
//! stops there too (its views end their processes). Nothing runs until an extension changes.

use creso_kit::{App, Context, Global, Subscription, Window};

use crate::workspace::CresoWorkspace;

/// Raised after every change of the installed extensions.
#[derive(Debug, Default)]
struct AddonsRevision(u64);

impl Global for AddonsRevision {}

/// Tells the other windows that the inventory changed; returns the new revision.
pub(super) fn announce(cx: &mut App) -> u64 {
    let revision = cx.default_global::<AddonsRevision>();
    revision.0 = revision.0.wrapping_add(1);
    revision.0
}

fn current(cx: &App) -> u64 {
    cx.try_global::<AddonsRevision>()
        .map_or(0, |revision| revision.0)
}

/// Reloads this window's inventory when another window changed it.
pub(in crate::workspace) fn watch_inventory(
    window: &Window,
    cx: &mut Context<'_, CresoWorkspace>,
) -> Subscription {
    cx.observe_global_in::<AddonsRevision>(window, |ws, window, cx| {
        let revision = current(cx);
        if ws.extensions.addons.seen_revision() != revision {
            ws.extensions.addons.set_seen_revision(revision);
            ws.load_addons(window, cx);
        }
    })
}
