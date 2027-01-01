use std::path::PathBuf;
use std::sync::Arc;

use creso_core::{FileDisplay, LineEnding, StatusBarItems, TextEncoding};
use creso_kit::App;

use super::super::{CresoWorkspace, StatusNotice};
use crate::app_state;
use crate::git_panel::{
    GitOperationStatus,
    status_sync::{StatusBarSyncModel, status_bar_sync_model},
};
use creso_ui_chat::AgentStatusBadge;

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

/// The project's environment indicator; absent when the project has no environments.
#[derive(PartialEq, Eq)]
pub(super) struct EnvironmentBadge {
    /// Active environment, `None` for the inherited variables.
    pub name: Option<String>,
    pub color: String,
    pub production: bool,
}

impl EnvironmentBadge {
    fn from_workspace(ws: &CresoWorkspace, cx: &App) -> Option<Self> {
        let root = crate::environments::active_root(ws)?;
        let set = &crate::environments::project(cx, &root)?.set;
        if set.is_empty() {
            return None;
        }
        let active = set.active_environment();
        Some(Self {
            name: active.map(|env| env.name.clone()),
            color: active.map_or_default(|env| env.color.clone()),
            production: active
                .is_some_and(creso_projects::environments::Environment::is_production),
        })
    }
}

#[derive(PartialEq, Eq)]
pub(super) struct StatusBarModel {
    pub items: StatusBarItems,
    pub path: Option<String>,
    pub identity: Option<String>,
    pub git: Option<GitBadges>,
    pub environment: Option<EnvironmentBadge>,
    pub extension_buttons: Arc<[super::super::extensions::StatusCommand]>,
    /// Status items of session extensions (`ui.views`).
    pub extension_views: Arc<[super::super::extensions::views::model::ViewStatusItem]>,
    /// SSH host of a remote project, always shown so remote files are never mistaken for local.
    pub remote: Option<crate::workspace::remote_project::RemoteStatus>,
    /// The computer of the project when it is another one, always shown.
    pub away: Option<super::super::away::AwayStatus>,
    pub notice: Option<StatusNotice>,
    pub theme_name: Option<String>,
    pub autosave: bool,
    pub wrap_label: &'static str,
    pub file_display: FileDisplay,
    pub zoom_label: Option<String>,
    pub language: &'static str,
    pub line_ending: LineEnding,
    pub encoding: TextEncoding,
    pub agent_badge: AgentStatusBadge,
    pub agent_visible: bool,
    pub chat_fullscreen: Option<bool>,
    /// Updates waiting under Settings → Extensions, shown as a number on the gear.
    pub extension_updates: usize,
}

impl StatusBarModel {
    pub(super) fn from_workspace(ws: &CresoWorkspace, cx: &App) -> Self {
        let config = &ws.config;
        let items = super::super::away::items(ws);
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
                            .map_or_else(|| doc.display_name(), creso_ssh::display)
                    },
                )
            }),
            identity: (items.git_identity && ws.git.repo.is_some())
                .then(|| ws.active_git_profile_label()),
            git: items
                .git_branch
                .then(|| GitBadges::from_workspace(ws))
                .flatten(),
            environment: items
                .environment
                .then(|| EnvironmentBadge::from_workspace(ws, cx))
                .flatten(),
            extension_buttons: ws.addon_buttons(),
            extension_views: ws.extensions.views.status_items(),
            remote: ws.explorer.remote.status.clone(),
            away: super::super::away::status(ws, cx),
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
                } else if doc.is_video() {
                    tr!("workspace.status_bar.video")
                } else if doc.is_media() {
                    tr!("workspace.status_bar.audio")
                } else if doc.is_custom() {
                    tr!("workspace.status_bar.extension")
                } else if doc.is_image() {
                    tr!("workspace.status_bar.image")
                } else {
                    doc.language().display_name()
                }
            }),
            line_ending: doc.map_or(LineEnding::Lf, creso_core::Document::line_ending),
            encoding: doc.map_or_else(TextEncoding::default, creso_core::Document::encoding),
            agent_badge: ws.status.badge,
            agent_visible: ws.chat().places().has_chat(),
            chat_fullscreen: (!ws.is_away()).then_some(ws.agent_fullscreen_open),
            extension_updates: super::super::extensions::update_count(ws),
        }
    }
}

fn wrap_label(configured: bool, effective: bool) -> &'static str {
    match (configured, effective) {
        (true, _) => tr!("workspace.status_bar.wrap_on"),
        (false, true) => tr!("workspace.status_bar.wrap_auto"),
        (false, false) => tr!("workspace.status_bar.wrap_off"),
    }
}

/// The one-line form of a status notice: its non-blank lines, trimmed and joined by a space, so
/// line breaks in a message (for example a multi-line Git error) never make the bar taller.
pub(super) fn one_line(message: &str) -> String {
    let mut line = String::with_capacity(message.len());
    for part in message
        .split(['\n', '\r'])
        .map(str::trim)
        .filter(|part| !part.is_empty())
    {
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(part);
    }
    line
}

#[cfg(test)]
mod tests {
    use super::one_line;

    #[test]
    fn distinguishes_configured_and_automatic_wrap() {
        use super::wrap_label;
        assert_eq!(wrap_label(true, false), "Wrap: On");
        assert_eq!(wrap_label(false, true), "Wrap: Auto");
        assert_eq!(wrap_label(false, false), "Wrap: Off");
    }

    #[test]
    fn keeps_a_single_line_message() {
        assert_eq!(one_line("Saved."), "Saved.");
        assert_eq!(one_line("  padded  "), "padded");
        assert_eq!(one_line(""), "");
    }

    #[test]
    fn joins_lines_and_drops_blank_ones() {
        let git = "Push failed: error: failed to push some refs\n\nhint: Updates were rejected\r\n  hint: pull first \n";
        assert_eq!(
            one_line(git),
            "Push failed: error: failed to push some refs hint: Updates were rejected hint: pull first"
        );
        assert_eq!(one_line("\n \r\n\t\n"), "");
    }

    #[test]
    fn treats_a_lone_carriage_return_as_a_break() {
        assert_eq!(one_line("first\rsecond"), "first second");
    }
}
