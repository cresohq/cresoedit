//! Saved projects offered by Settings → Remote → "Add Saved Project ▾".
//!
//! Whether a saved project's folder still exists is checked on the background executor when the
//! section is shown, so rendering never waits for the file system (slow or disconnected volumes).

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use creso_core::RemoteAccessConfig;
use creso_projects::ProjectEntry;
use gpui_kit::Context;

use crate::app_state;
use crate::modals::ActiveModal;
use crate::settings_modal::section::{settings_names_match, settings_query_matches};
use crate::workspace::CresoWorkspace;

/// Title of the Settings section listing pinned remote projects.
pub(super) const SECTION_TITLE: creso_i18n::Key =
    tr_key!("settings.saved.always_available_projects");
/// Search keywords of that section.
pub(super) const SECTION_KEYWORDS: &[&str] = &[
    "remote",
    "projects",
    "background",
    "headless",
    "always",
    "pinned",
    "folder",
    "window",
];
/// Label of the row holding the pinned projects and the "Add Saved Project" menu.
pub(super) const ROW_LABEL: creso_i18n::Key = tr_key!("settings.saved.pinned_remote_projects");
/// Search keywords of that row.
pub(super) const ROW_KEYWORDS: &[&str] =
    &["projects", "background", "headless", "always", "pinned"];

/// Monotonic ticket so a stale background check cannot overwrite a newer one.
static NEXT_SAVED_FOLDER_CHECK: AtomicU64 = AtomicU64::new(1);

/// Saved project roots found on disk, checked off the UI thread while Settings is open.
#[derive(Debug, Clone, Default)]
pub(crate) struct SavedProjectFolders {
    /// Roots that existed at the last finished check (empty until the first one finishes).
    existing: HashSet<PathBuf>,
    /// Ticket of the check in flight, if any.
    checking: Option<u64>,
    /// Whether a check has finished since Settings opened.
    checked: bool,
}

impl SavedProjectFolders {
    /// Roots that existed at the last finished check.
    pub(crate) const fn existing(&self) -> &HashSet<PathBuf> {
        &self.existing
    }
}

/// Whether the pinned remote projects section is visible for the Settings search `query`.
pub(crate) fn saved_projects_section_visible(query: &str) -> bool {
    let query = query.trim().to_lowercase();
    settings_names_match(&query, &[SECTION_TITLE, ROW_LABEL])
        || settings_query_matches(&query, SECTION_KEYWORDS)
}

/// Saved projects that can still be pinned: their folder exists and they are not pinned yet.
///
/// Pure: reads the cached `existing` roots instead of the file system, so it is safe in `render`.
pub(super) fn unpinned_saved_projects<'a>(
    entries: impl IntoIterator<Item = &'a ProjectEntry>,
    existing: &HashSet<PathBuf>,
    remote: &RemoteAccessConfig,
) -> Vec<(String, PathBuf)> {
    entries
        .into_iter()
        .filter(|entry| {
            existing.contains(&entry.root_path) && !remote.is_project_pinned(&entry.root_path)
        })
        .map(|entry| (entry.name.clone(), entry.root_path.clone()))
        .collect()
}

/// Keeps only the roots whose folder exists (remote roots always count). Touches the file system.
pub(super) fn probe_existing_roots(roots: Vec<PathBuf>) -> HashSet<PathBuf> {
    roots
        .into_iter()
        .filter(|root| ProjectEntry::root_exists(root))
        .collect()
}

fn saved_folders_mut(ws: &mut CresoWorkspace) -> Option<&mut SavedProjectFolders> {
    match &mut ws.modal.active {
        Some(ActiveModal::Settings(settings)) => Some(&mut settings.remote_saved_folders),
        _ => None,
    }
}

/// Checks which saved project folders exist on the background executor and stores the result
/// in the open Settings modal.
///
/// Does nothing without an open Settings modal or while a check runs. Without `force`, an earlier
/// finished check is reused (settings search calls this on every keystroke). A single sequential
/// probe keeps a hanging volume from tying up more than one background thread.
pub(crate) fn refresh_saved_project_folders(
    ws: &mut CresoWorkspace,
    force: bool,
    cx: &Context<'_, CresoWorkspace>,
) {
    let Some(state) = saved_folders_mut(ws) else {
        return;
    };
    if state.checking.is_some() || (state.checked && !force) {
        return;
    }
    let ticket = NEXT_SAVED_FOLDER_CHECK.fetch_add(1, Ordering::Relaxed);
    state.checking = Some(ticket);
    let roots: Vec<PathBuf> = app_state::project_store(cx)
        .filter_projects("")
        .into_iter()
        .map(|entry| entry.root_path.clone())
        .collect();

    cx.spawn(async move |this, cx| {
        let existing = cx
            .background_executor()
            .spawn(async move { probe_existing_roots(roots) })
            .await;
        let _ = this.update(cx, |ws, cx| {
            if let Some(state) = saved_folders_mut(ws)
                && state.checking == Some(ticket)
            {
                state.checking = None;
                state.checked = true;
                if state.existing != existing {
                    state.existing = existing;
                    cx.notify();
                }
            }
        });
    })
    .detach();
}

#[cfg(test)]
mod tests;
