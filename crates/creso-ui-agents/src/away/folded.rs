//! Which lists of projects are folded in the overview.

use creso_chats_client::computers::Folds;
use creso_kit::App;

use super::{Computers, by_id, save};

pub(super) fn folds(cx: &App) -> Folds {
    cx.try_global::<Computers>()
        .map_or_default(|all| all.folds.clone())
}

/// The saved preference, even while a search reveals the projects. None means this computer.
#[must_use]
pub fn folded(id: Option<&str>, cx: &App) -> bool {
    cx.try_global::<Computers>()
        .is_some_and(|all| id.map_or(all.folds.local, |id| all.folds.remote.contains(id)))
}

/// Toggle a Projects section in all windows.
pub fn toggle_projects(id: Option<&str>, cx: &mut App) {
    if id.is_some_and(|id| by_id(id, cx).is_none()) {
        return;
    }
    let folds = &mut cx.default_global::<Computers>().folds;
    if let Some(id) = id {
        if !folds.remote.remove(id) {
            folds.remote.insert(id.to_owned());
        }
    } else {
        folds.local = !folds.local;
    }
    save(cx);
}
