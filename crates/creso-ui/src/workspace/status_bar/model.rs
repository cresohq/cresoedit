use std::path::PathBuf;

use creso_core::{FileDisplay, LineEnding, StatusBarItems};
use gpui_kit::App;

use super::super::{CresoWorkspace, StatusNotice};
use crate::agent_panel::AgentStatusBadge;
use crate::app_state;
use crate::git_panel::{
    GitOperationStatus,
    status_sync::{StatusBarSyncModel, status_bar_sync_model},
};

#[derive(PartialEq, Eq)]
pub(super) struct GitBadges {
    pub branch: String,
    pub root: PathBuf,
    pub changes: usize,
    pub syncing: bool,
    pub sync_button: Option<StatusBarSyncModel>,
}

impl GitBadges {
    fn from_workspace(ws: &CresoWorkspace) -> Option<Self> {
        let summary = ws.git.summary.as_ref()?;
        let root = ws.root_git_repo_root()?;
        let operation = ws.git.operation_status.as_ref();
        let syncing = operation.is_some_and(GitOperationStatus::is_remote_running);
        let busy = operation.is_some_and(GitOperationStatus::is_busy);
        Some(Self {
            branch: summary.branch.clone(),
            root,
            changes: ws.total_git_changes(),
            syncing,
            sync_button: ws
                .config
                .git
                .enable_status_bar_sync
                .then(|| status_bar_sync_model(summary, syncing, busy))
                .flatten(),
        })
    }
}

#[derive(PartialEq, Eq)]
pub(super) struct StatusBarModel {
    pub items: StatusBarItems,
    pub path: Option<String>,
    pub identity: Option<String>,
    pub git: Option<GitBadges>,
    pub notice: Option<StatusNotice>,
    pub theme_name: Option<String>,
    pub autosave: bool,
    pub wrap_label: &'static str,
    pub file_display: FileDisplay,
    pub zoom_label: Option<String>,
    pub language: &'static str,
    pub line_ending: LineEnding,
    pub agent_badge: AgentStatusBadge,
    pub agent_visible: bool,
}

impl StatusBarModel {
    pub(super) fn from_workspace(ws: &CresoWorkspace, cx: &App) -> Self {
        let config = &ws.config;
        let items = config.status_bar;
        let doc = ws.active_focused_document();
        Self {
            items,
            path: items.file_path.then(|| {
                doc.map_or_else(
                    || {
                        ws.active_project_name(cx).unwrap_or_else(|| {
                            format!("{} v{}", ws.metadata.name(), ws.metadata.version())
                        })
                    },
                    |doc| {
                        doc.path()
                            .map_or_else(|| doc.display_name(), |path| path.display().to_string())
                    },
                )
            }),
            identity: (items.git_identity && ws.git.repo.is_some())
                .then(|| ws.active_git_profile_label()),
            git: items
                .git_branch
                .then(|| GitBadges::from_workspace(ws))
                .flatten(),
            notice: ws.status.notice.clone().filter(|_| items.status_message),
            theme_name: items.theme.then(|| {
                app_state::themes(cx).get(ws.active_theme_id()).map_or_else(
                    || config.theme_id.clone(),
                    |scheme| scheme.config.name.to_string(),
                )
            }),
            autosave: config.autosave,
            wrap_label: wrap_label(
                config.soft_wrap,
                doc.and_then(|doc| ws.editors.get(&doc.id()))
                    .is_some_and(|slot| slot.soft_wrap.get()),
            ),
            file_display: config.file_display,
            zoom_label: items
                .zoom_level
                .then(|| format!("{:.0}%", config.ui_scale * 100.0)),
            language: doc.map_or("—", |doc| {
                if doc.is_svg() {
                    "SVG"
                } else if doc.is_pdf() {
                    "PDF"
                } else if doc.is_image() {
                    "Image"
                } else {
                    doc.language().display_name()
                }
            }),
            line_ending: doc.map_or(LineEnding::Lf, creso_core::Document::line_ending),
            agent_badge: ws.status.badge,
            agent_visible: config.agent_dock_visible || ws.agent_fullscreen_open,
        }
    }
}

const fn wrap_label(configured: bool, effective: bool) -> &'static str {
    match (configured, effective) {
        (true, _) => "Wrap: On",
        (false, true) => "Wrap: Auto",
        (false, false) => "Wrap: Off",
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn distinguishes_configured_and_automatic_wrap() {
        use super::wrap_label;
        assert_eq!(wrap_label(true, false), "Wrap: On");
        assert_eq!(wrap_label(false, true), "Wrap: Auto");
        assert_eq!(wrap_label(false, false), "Wrap: Off");
    }
}
