//! Settings → Files & Folders → Local History: the switch, the limits, the disk space it uses,
//! and clearing it. The size is only measured while the section is shown.

use std::sync::atomic::{AtomicU64, Ordering};

use creso_core::format_disk_size;
use gpui_kit::{Context, Window};
use tracing::warn;

use super::LocalHistory;
use crate::modals::ActiveModal;
use crate::settings_modal::section::settings_query_matches;
use crate::workspace::CresoWorkspace;

/// Title of the Settings page that holds the section.
const PAGE_TITLE: &str = "Files & Folders";
/// Tells measurements apart, so an older one never overwrites a newer one (after Clear).
static NEXT_MEASUREMENT: AtomicU64 = AtomicU64::new(0);

/// Title of the Settings section.
pub(crate) const SECTION_TITLE: &str = "Local History";
/// Search words that show the whole section.
pub(crate) const SECTION_KEYWORDS: &[&str] = &[
    "history",
    "versions",
    "restore",
    "undo changes",
    "disk space",
];
/// Row labels with their search words, in display order.
pub(crate) const ROWS: &[(&str, &[&str])] = &[
    ("Record Local History", &["record", "on", "off", "enable"]),
    ("Keep for", &["days", "age", "retention"]),
    ("Maximum size per project", &["size", "limit", "mb", "gb"]),
    ("Disk space", &["usage", "clear", "delete"]),
];

/// Disk space Local History uses, measured on demand.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum LocalHistoryUsage {
    /// Not measured since the section was last shown or changed.
    #[default]
    Unknown,
    Measuring(u64),
    Measured {
        /// The open project, `None` without a project.
        project: Option<u64>,
        total: u64,
    },
}

impl LocalHistoryUsage {
    /// The text shown in the Disk space row.
    pub(crate) fn summary(self) -> String {
        match self {
            Self::Unknown | Self::Measuring(_) => String::from("Measuring…"),
            Self::Measured {
                project: Some(project),
                total,
            } => format!(
                "This project: {} · All projects: {}",
                format_disk_size(project),
                format_disk_size(total)
            ),
            Self::Measured {
                project: None,
                total,
            } => format!("All projects: {}", format_disk_size(total)),
        }
    }
}

/// Whether the Local History section is shown for the Settings search `query`.
pub(crate) fn local_history_section_visible(query: &str) -> bool {
    let query = query.trim().to_lowercase();
    settings_query_matches(&query, &[PAGE_TITLE, SECTION_TITLE])
        || settings_query_matches(&query, SECTION_KEYWORDS)
        || ROWS.iter().any(|(label, keywords)| {
            settings_query_matches(&query, &[label]) || settings_query_matches(&query, keywords)
        })
}

/// Which history **Clear** deletes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ClearScope {
    Project,
    All,
}

fn settings_usage_mut(ws: &mut CresoWorkspace) -> Option<&mut LocalHistoryUsage> {
    match &mut ws.modal.active {
        Some(ActiveModal::Settings(settings)) => Some(&mut settings.local_history_usage),
        _ => None,
    }
}

/// Measures the disk space of Local History in the background unless it is known already.
/// Called when the Settings section becomes visible.
pub(crate) fn measure_usage(ws: &mut CresoWorkspace, cx: &Context<'_, CresoWorkspace>) {
    let root = ws.explorer.root_path().map(std::path::Path::to_path_buf);
    let Some(usage) = settings_usage_mut(ws) else {
        return;
    };
    if *usage != LocalHistoryUsage::Unknown {
        return;
    }
    let ticket = NEXT_MEASUREMENT.fetch_add(1, Ordering::Relaxed);
    *usage = LocalHistoryUsage::Measuring(ticket);
    cx.spawn(async move |this, cx| {
        let store = match root {
            Some(root) => Some(LocalHistory::store_for(root, cx).await),
            None => None,
        };
        let measured = cx
            .background_executor()
            .spawn(async move {
                LocalHistoryUsage::Measured {
                    project: store.map(|store| store.disk_usage()),
                    total: creso_history::total_disk_usage(&LocalHistory::data_root()),
                }
            })
            .await;
        let _ = this.update(cx, |ws, cx| {
            if let Some(usage) = settings_usage_mut(ws)
                && *usage == LocalHistoryUsage::Measuring(ticket)
            {
                *usage = measured;
                cx.notify();
            }
        });
    })
    .detach();
}

/// Turns recording on or off.
pub(crate) fn set_enabled(
    ws: &mut CresoWorkspace,
    enabled: bool,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    if ws.config.local_history.enabled == enabled {
        return;
    }
    ws.config.local_history.enabled = enabled;
    ws.persist_config_async(cx);
    ws.sync_local_history_recording(true, cx);
    ws.set_info(if enabled {
        "Local History: On"
    } else {
        "Local History: Off"
    });
    cx.notify();
}

/// Moves **Keep for** one step. The stores compact with the new limit in the background.
pub(crate) fn step_keep(ws: &mut CresoWorkspace, up: bool, cx: &mut Context<'_, CresoWorkspace>) {
    ws.config.local_history.step_keep_days(up);
    ws.persist_config_async(cx);
    cx.notify();
}

/// Moves **Maximum size per project** one step.
pub(crate) fn step_max_size(
    ws: &mut CresoWorkspace,
    up: bool,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    ws.config.local_history.step_max_size(up);
    ws.persist_config_async(cx);
    cx.notify();
}

/// Asks for confirmation, then deletes the stored history of `scope`.
pub(crate) fn clear(
    ws: &CresoWorkspace,
    scope: ClearScope,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let root = ws.explorer.root_path().map(std::path::Path::to_path_buf);
    let (title, detail) = match scope {
        ClearScope::Project if root.is_none() => return,
        ClearScope::Project => (
            "Clear the Local History of this project?",
            "Every recorded version of its files is deleted. Undo changes on earlier agent messages stops working for this project.",
        ),
        ClearScope::All => (
            "Clear the Local History of all projects?",
            "Every recorded version of every project is deleted. Undo changes on earlier agent messages stops working.",
        ),
    };
    let answer = crate::modals::ConfirmDialog::new("clear-local-history", title)
        .detail(detail)
        .secondary("Cancel")
        .danger("Clear")
        .open(window, cx);
    cx.spawn(async move |this, cx| {
        if answer.await != Some(1) {
            return;
        }
        let project = match (scope, root) {
            (ClearScope::Project, Some(root)) => Some(LocalHistory::store_for(root, cx).await),
            (ClearScope::Project, None) => return,
            (ClearScope::All, _) => None,
        };
        let open = cx.update(|cx| LocalHistory::open_stores(cx));
        let result = cx
            .background_executor()
            .spawn(async move {
                project.map_or_else(
                    || creso_history::clear_all(&LocalHistory::data_root(), &open),
                    |store| store.clear(),
                )
            })
            .await;
        let _ = this.update(cx, |ws, cx| {
            match result {
                Ok(()) => ws.set_info(match scope {
                    ClearScope::Project => "Cleared the Local History of this project.",
                    ClearScope::All => "Cleared the Local History of all projects.",
                }),
                Err(err) => {
                    warn!(?err, "Could not clear the local history");
                    ws.set_error(format!("Could not clear the Local History. {err}"));
                }
            }
            if let Some(usage) = settings_usage_mut(ws) {
                *usage = LocalHistoryUsage::Unknown;
            }
            measure_usage(ws, cx);
            cx.notify();
        });
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::{LocalHistoryUsage, local_history_section_visible};

    #[test]
    fn section_shows_for_its_rows_and_keywords_only() {
        assert!(local_history_section_visible(""));
        assert!(local_history_section_visible("history"));
        assert!(local_history_section_visible("Keep"));
        assert!(local_history_section_visible("disk"));
        assert!(local_history_section_visible("files"));
        assert!(!local_history_section_visible("autosave"));
    }

    #[test]
    fn summary_names_the_project_and_the_total() {
        assert_eq!(LocalHistoryUsage::Unknown.summary(), "Measuring…");
        let measured = LocalHistoryUsage::Measured {
            project: Some(2048),
            total: 3 * 1024 * 1024,
        };
        assert_eq!(
            measured.summary(),
            "This project: 2 KB · All projects: 3.0 MB"
        );
        let without_project = LocalHistoryUsage::Measured {
            project: None,
            total: 0,
        };
        assert_eq!(without_project.summary(), "All projects: 0 KB");
    }
}
