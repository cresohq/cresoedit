//! What another computer hears about this one.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use creso_agents::AgentProfilesConfig;
use creso_chats_client::clis::Clis;
use creso_chats_client::project::display_name;
use creso_chats_client::protocol::{AboutComputer, AwayProject};
use creso_pilot::routine::next_run::{system_utc_offset_secs, system_zone_name};

use crate::context::Cx;
use crate::editors::PhoneViews as _;

/// This computer, for a program that sees only the projects `available`.
pub(in crate::clients) fn about(available: &[&PathBuf], cx: &Cx<'_>) -> AboutComputer {
    let settings = cx.settings();
    let (pilots, routines) = cx.phone_views();
    let pilots: BTreeMap<_, _> = pilots.into_iter().collect();
    let routines: BTreeMap<_, _> = routines.into_iter().collect();
    let projects = available.iter().map(|path| AwayProject {
        path: (*path).clone(),
        name: display_name(path),
        pilot: pilots.get(*path).map(|pilot| Arc::clone(pilot)),
        routines: routines.get(*path).map(|routines| Arc::clone(routines)),
    });
    AboutComputer {
        name: super::bridge(cx).map_or_else(String::new, |bridge| bridge.host_name().to_owned()),
        allow_approvals: settings.is_none_or(|settings| settings.remote.allow_approvals),
        planned_messages: settings.is_none_or(|settings| settings.planned_messages),
        delegation: settings.map_or_default(|settings| settings.delegation.clone()),
        editor_open: cx.has_editor(),
        time_zone: system_zone_name(),
        utc_offset_secs: system_utc_offset_secs(),
        profiles: Arc::new(
            cx.profiles()
                .map_or_default(|profiles| shown_profiles(profiles, available)),
        ),
        projects: projects.collect(),
    }
}

/// The accounts without what only this computer uses: programs, folders, and addresses, and the
/// projects that are not available.
fn shown_profiles(profiles: &AgentProfilesConfig, available: &[&PathBuf]) -> AgentProfilesConfig {
    let mut shown = profiles.clone();
    shown.custom_binaries.clear();
    shown.ollama.host.clear();
    for profile in &mut shown.profiles {
        profile.config_dir = None;
        if let Some(ollama) = &mut profile.ollama {
            ollama.host.clear();
        }
        if let Some(server) = &mut profile.custom_server {
            server.base_url.clear();
        }
    }
    for server in &mut shown.custom_servers {
        server.base_url.clear();
    }
    shown.workspace_prefs.retain(|project, _| {
        available
            .iter()
            .any(|path| path.as_path() == Path::new(project))
    });
    shown
}

/// The agent CLIs without their folders, and without what is installed or signed in to: that is
/// done on this computer.
pub(in crate::clients) fn clis(clis: &Clis) -> Clis {
    let mut shown = clis.clone();
    shown.cli_tasks.clear();
    shown.claude_cli_path = None;
    for status in shown.cli_statuses.values_mut() {
        status.binary_path = status
            .binary_path
            .as_ref()
            .map(|path| path.file_name().map_or_else(PathBuf::new, PathBuf::from));
        status.detail = None;
        status.latest_version = None;
        status.update_available = None;
    }
    shown
}
