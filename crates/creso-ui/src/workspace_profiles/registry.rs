//! App-wide Workspace Profiles state: the saved profiles, which profile each window without a
//! project chose, and the background load and saves of `workspace-profiles.toml`.
//!
//! Nothing is read until a project opens or the profiles are first shown. Saves run in the
//! background, newest state last; a file that could not be read is never overwritten.

use std::collections::HashMap;
use std::path::PathBuf;

use creso_core::workspace_profiles::{ProfileError, WorkspaceProfile, WorkspaceProfiles};
use creso_kit::{App, BorrowAppContext as _, Global, WindowId};

/// Loading state of the saved profiles.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ProfilesLoad {
    /// The background read is still running.
    Loading,
    /// `store` reflects the file and may be changed.
    Loaded,
    /// The file could not be read; nothing is written so it is not lost.
    Failed(String),
}

/// Saved profiles shared by every window.
pub(crate) struct ProfileRegistry {
    pub(crate) store: WorkspaceProfiles,
    pub(crate) load: ProfilesLoad,
    /// Profile chosen in each window that has no project (project windows use assignments).
    window_choices: HashMap<WindowId, String>,
    /// Windows whose project opened before the profiles were read, with that project.
    pending_apply: Vec<(WindowId, PathBuf)>,
    writer: async_channel::Sender<WorkspaceProfiles>,
}

impl Global for ProfileRegistry {}

impl ProfileRegistry {
    /// The profile `window` chose while it has no project.
    pub(crate) fn window_choice(&self, window: WindowId) -> Option<&WorkspaceProfile> {
        self.store.get(self.window_choices.get(&window)?)
    }
}

/// The registry, once [`ensure_loaded`] ran.
pub(crate) fn registry(cx: &App) -> Option<&ProfileRegistry> {
    cx.try_global::<ProfileRegistry>()
}

/// Starts reading the profiles unless that happened already in this session.
pub(crate) fn ensure_loaded(cx: &mut App) {
    if cx.has_global::<ProfileRegistry>() {
        return;
    }
    let writer = spawn_writer(cx);
    cx.set_global(ProfileRegistry {
        store: WorkspaceProfiles::default(),
        load: ProfilesLoad::Loading,
        window_choices: HashMap::new(),
        pending_apply: Vec::new(),
        writer,
    });
    cx.spawn(async move |cx| {
        let result = cx
            .background_executor()
            .spawn(async move { WorkspaceProfiles::load(&WorkspaceProfiles::default_path()) })
            .await;
        let pending = cx.update(|cx| {
            cx.update_global::<ProfileRegistry, _>(|registry, _| {
                match result {
                    Ok(store) => {
                        registry.store = store;
                        registry.load = ProfilesLoad::Loaded;
                    }
                    Err(err) => {
                        tracing::warn!(%err, "could not read workspace profiles");
                        registry.load = ProfilesLoad::Failed(err.to_string());
                    }
                }
                std::mem::take(&mut registry.pending_apply)
            })
        });
        cx.update(|cx| super::bridge::apply_after_load(pending, cx));
    })
    .detach();
}

/// Remembers that `window` opened `root` before the profiles were read.
pub(crate) fn defer_apply(window: WindowId, root: PathBuf, cx: &mut App) {
    cx.update_global::<ProfileRegistry, _>(|registry, _| {
        registry.pending_apply.retain(|(id, _)| *id != window);
        registry.pending_apply.push((window, root));
    });
}

/// Applies `change` to the profiles and saves them in the background.
///
/// # Errors
///
/// A message when the profiles are not loaded (yet), or the change's own error. Nothing changes
/// in either case.
pub(crate) fn modify<R>(
    cx: &mut App,
    change: impl FnOnce(&mut WorkspaceProfiles) -> Result<R, ProfileError>,
) -> Result<R, String> {
    let Some(current) = registry(cx) else {
        return Err(tr!("app.registry.workspace_profiles_are_still_loading").to_owned());
    };
    match &current.load {
        ProfilesLoad::Loaded => {}
        ProfilesLoad::Loading => {
            return Err(tr!("app.registry.workspace_profiles_are_still_loading").to_owned());
        }
        ProfilesLoad::Failed(err) => {
            return Err(tr!("app.shared.workspace_profiles_could_not_be_read", err));
        }
    }
    let mut next = current.store.clone();
    let result = change(&mut next).map_err(|err| err.to_string())?;
    if next != current.store {
        cx.update_global::<ProfileRegistry, _>(|registry, _| {
            let removed: Vec<String> = registry
                .window_choices
                .values()
                .filter(|id| next.get(id).is_none())
                .cloned()
                .collect();
            registry
                .window_choices
                .retain(|_, id| !removed.contains(id));
            registry.store = next;
            if registry.writer.try_send(registry.store.clone()).is_err() {
                tracing::warn!("workspace profile writer stopped");
            }
        });
    }
    Ok(result)
}

/// Keeps the profiles of projects in a renamed folder.
///
/// # Errors
///
/// A message when the profiles could not be read, so nothing changed.
pub(crate) fn follow_folder_move(
    moved: &creso_core::FolderMove,
    cx: &mut App,
) -> Result<(), String> {
    modify(cx, |store| {
        store.follow_folder_move(moved);
        Ok(())
    })
}

/// Sets (or with `None` clears) the profile of a window without a project. Returns whether it
/// changed.
pub(crate) fn set_window_choice(window: WindowId, id: Option<&str>, cx: &mut App) -> bool {
    let current = registry(cx).and_then(|registry| registry.window_choices.get(&window));
    if current.map(String::as_str) == id {
        return false;
    }
    cx.update_global::<ProfileRegistry, _>(|registry, _| match id {
        Some(id) => {
            registry.window_choices.insert(window, id.to_owned());
        }
        None => {
            registry.window_choices.remove(&window);
        }
    });
    true
}

/// Forgets a closed window.
pub(crate) fn forget_window(window: WindowId, cx: &mut App) {
    let known = registry(cx).is_some_and(|registry| {
        registry.window_choices.contains_key(&window)
            || registry.pending_apply.iter().any(|(id, _)| *id == window)
    });
    if known {
        cx.update_global::<ProfileRegistry, _>(|registry, _| {
            registry.window_choices.remove(&window);
            registry.pending_apply.retain(|(id, _)| *id != window);
        });
    }
}

/// Writes the newest snapshot in the background; snapshots queued behind it are skipped.
fn spawn_writer(cx: &App) -> async_channel::Sender<WorkspaceProfiles> {
    let (tx, rx) = async_channel::unbounded::<WorkspaceProfiles>();
    cx.background_executor()
        .spawn(async move {
            while let Ok(mut latest) = rx.recv().await {
                while let Ok(next) = rx.try_recv() {
                    latest = next;
                }
                if let Err(err) = latest.save_to(&WorkspaceProfiles::default_path()) {
                    tracing::warn!(?err, "could not save workspace profiles");
                }
            }
        })
        .detach();
    tx
}
