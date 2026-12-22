//! UI-thread side of the setup tools: finds the window of the calling chat, gathers the live
//! state into a [`SetupContext`], and answers or opens the proposal dialog.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use creso_agents::creso_mcp::model::CallerIdentity;
use creso_agents::creso_mcp::setup::ChangeOutcome;
use creso_pilot::routine::calendar::CivilDate;
use creso_ui_shared::actions::{SHORTCUT_SPECS, ShortcutSpec};
use gpui_kit::{
    AnyWindowHandle, App, BorrowAppContext as _, Entity, Global, Keystroke, OperatingSystem,
};

use super::context::{CatalogEntry, DiskState, InstalledEntry, SetupContext};
use super::proposal::{Proposal, plan, set_aside_refused, with_refused};
use super::read::read;
use crate::app_state::AppState;
use crate::creso_mcp::setup::{SetupQuery, chat_label};
use crate::pilot::PilotHub;
use crate::routines::RoutinesHub;
use crate::settings_modal::SettingsCategory;
use crate::workspace::CresoWorkspace;
use crate::workspace::extensions::addon_store::{addon_catalog, installed_addons};

/// The window a chat's setup calls go to.
#[derive(Clone)]
pub(super) struct Target {
    pub(super) handle: AnyWindowHandle,
    pub(super) workspace: Entity<CresoWorkspace>,
}

/// Chats with a proposal waiting for the user: one at a time per chat.
#[derive(Default)]
pub(super) struct PendingProposals(HashSet<(PathBuf, String)>);

impl Global for PendingProposals {}

impl PendingProposals {
    fn key(caller: &CallerIdentity) -> (PathBuf, String) {
        (caller.project_root.clone(), caller.chat_id.clone())
    }

    /// Marks `caller` as waiting; `false` when it already was.
    fn start(caller: &CallerIdentity, cx: &mut App) -> bool {
        let key = Self::key(caller);
        cx.default_global::<Self>().0.insert(key)
    }

    /// Clears the mark of `caller`.
    pub(super) fn finish(caller: &CallerIdentity, cx: &mut App) {
        let key = Self::key(caller);
        if cx
            .try_global::<Self>()
            .is_some_and(|pending| pending.0.contains(&key))
        {
            cx.update_global::<Self, _>(|pending, _| pending.0.remove(&key));
        }
    }
}

/// Runs on the UI thread.
pub(crate) fn answer(query: SetupQuery, cx: &mut App) {
    match query {
        SetupQuery::GetSettings {
            caller,
            section,
            keys,
            disk,
            reply,
        } => {
            let result = find_target(&caller, cx)
                .ok_or_else(no_window)
                .and_then(|target| {
                    let ctx = context(&target, &caller, disk, cx);
                    read(section.as_deref(), &keys, &ctx, &available_shortcuts(&ctx))
                });
            let _ = reply.try_send(result);
        }
        SetupQuery::OpenSettings {
            caller,
            section,
            reply,
        } => {
            let _ = reply.try_send(open_settings(&caller, &section, cx));
        }
        SetupQuery::Propose {
            caller,
            requests,
            reason,
            disk,
            reply,
        } => {
            let result = start_proposal(&caller, &requests, reason, disk, reply.clone(), cx);
            if let Err(error) = result {
                let _ = reply.try_send(error);
            }
        }
    }
}

fn no_window() -> String {
    String::from("No CresoEdit window is open.")
}

/// Checks the proposal and opens the dialog. `Err` carries the answer for the agent.
fn start_proposal(
    caller: &CallerIdentity,
    requests: &[Result<creso_agents::creso_mcp::setup::ChangeRequest, String>],
    reason: Option<String>,
    disk: DiskState,
    reply: std::sync::mpsc::SyncSender<Result<Vec<ChangeOutcome>, String>>,
    cx: &mut App,
) -> Result<(), Result<Vec<ChangeOutcome>, String>> {
    let allowed = cx
        .try_global::<AppState>()
        .is_some_and(|app| app.config.agent_setup_changes && app.config.cresoedit_mcp_server);
    if !allowed {
        return Err(Err(String::from(
            "Proposing changes is turned off in Settings → Agents.",
        )));
    }
    let target = find_target(caller, cx).ok_or_else(|| Err(no_window()))?;
    let ctx = context(&target, caller, disk, cx);
    let (requests, refused) = set_aside_refused(requests, &ctx);
    let changes = plan(&requests, &ctx).map_err(|outcomes| Ok(with_refused(&refused, outcomes)))?;
    if changes.is_empty() {
        if !refused.is_empty() {
            return Err(Ok(with_refused(&refused, Vec::new())));
        }
        return Err(Err(String::from("The proposal has no changes.")));
    }
    if !PendingProposals::start(caller, cx) {
        return Err(Err(String::from(
            "This chat already has a proposal waiting for the user. Wait for its result.",
        )));
    }
    let proposal = Proposal::new(chat_label(&caller.chat_id, cx), reason, changes);
    super::dialog::open(
        target,
        caller.clone(),
        ctx.project_root,
        proposal,
        refused,
        reply,
        cx,
    );
    Ok(())
}

fn open_settings(caller: &CallerIdentity, section: &str, cx: &mut App) -> Result<(), String> {
    let category = category(section).ok_or_else(|| {
        format!("Unknown settings page `{section}`. See the tool description for the pages.")
    })?;
    let target = find_target(caller, cx).ok_or_else(no_window)?;
    target
        .handle
        .update(cx, |_, window, cx| {
            window.activate_window();
            target.workspace.update(cx, |ws, cx| {
                // An open Settings window may hold edits the user has not saved.
                if !matches!(
                    ws.modal.active,
                    Some(crate::modals::ActiveModal::Settings(_))
                ) {
                    ws.open_settings_modal(window, cx);
                }
                ws.set_settings_category(category, window, cx);
            });
        })
        .map_err(|_| no_window())
}

/// The Settings page named `section`.
pub(super) fn category(section: &str) -> Option<SettingsCategory> {
    Some(
        match section
            .trim()
            .to_ascii_lowercase()
            .replace([' ', '-'], "_")
            .as_str()
        {
            "editor" | "font" | "languages" => SettingsCategory::Editor,
            "appearance" => SettingsCategory::Appearance,
            "files" => SettingsCategory::Files,
            "shortcuts" | "keybindings" => SettingsCategory::Shortcuts,
            "profiles" | "agent_profiles" | "accounts" => SettingsCategory::Profiles,
            "tasks" => SettingsCategory::Tasks,
            "environments" => SettingsCategory::Environments,
            "git" => SettingsCategory::Git,
            "terminal" => SettingsCategory::Terminal,
            "providers" => SettingsCategory::Providers,
            "mcp_servers" | "mcp" => SettingsCategory::McpServers,
            "agents" | "routines" => SettingsCategory::Agents,
            "delegation" => SettingsCategory::Delegation,
            "pilot" | "creso_pilot" => SettingsCategory::Pilot,
            "skills" => SettingsCategory::Skills,
            "remote" => SettingsCategory::Remote,
            "speech" => SettingsCategory::Speech,
            "extensions" => SettingsCategory::Extensions,
            "application" => SettingsCategory::Application,
            _ => return None,
        },
    )
}

/// The window showing the caller's project, else the first open window (settings are shared).
fn find_target(caller: &CallerIdentity, cx: &App) -> Option<Target> {
    let app = cx.try_global::<AppState>()?;
    let mut first = None;
    for tracked in &app.windows {
        let Some(workspace) = tracked.workspace.upgrade() else {
            continue;
        };
        let target = Target {
            handle: tracked.handle,
            workspace,
        };
        let shows = target
            .workspace
            .read(cx)
            .explorer
            .root_path()
            .is_some_and(|root| root == caller.project_root || root == caller.cwd);
        if shows {
            return Some(target);
        }
        first.get_or_insert(target);
    }
    first
}

fn available_shortcuts(ctx: &SetupContext) -> Vec<&'static ShortcutSpec> {
    SHORTCUT_SPECS
        .iter()
        .filter(|spec| spec.is_available(&ctx.config))
        .collect()
}

fn keystroke_ok(keys: &str) -> bool {
    // Spellings with `secondary-` resolve per OS; either OS answers whether the key parses.
    Keystroke::parse_with_os(keys, OperatingSystem::Mac).is_ok()
}

/// Gathers everything a proposal or a read is checked against.
fn context(target: &Target, caller: &CallerIdentity, disk: DiskState, cx: &App) -> SetupContext {
    let ws = target.workspace.read(cx);
    let config = ws.config.clone();
    let shortcut_ids = SHORTCUT_SPECS
        .iter()
        .filter(|spec| spec.is_available(&config))
        .map(|spec| spec.id)
        .collect();
    let project = caller.project_root.as_path();
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let now_secs = i64::try_from(now.as_secs()).unwrap_or(i64::MAX);
    SetupContext {
        theme_ids: crate::app_state::themes(cx)
            .matching("")
            .into_iter()
            .map(|(id, _)| id.clone())
            .collect(),
        shortcut_ids,
        keystroke_ok,
        catalog: catalog(ws),
        installed: installed(ws),
        extension_mcp_keys: extension_mcp_keys(ws),
        mcp_refusal: mcp_refusal(caller, &config),
        profiles: ws.agent_state(cx).profiles.clone(),
        live_pilot: PilotHub::get(project, cx).and_then(|pilot| pilot.read(cx).settings().cloned()),
        live_routines: live_routines(project, cx),
        disk,
        project_root: caller.project_root.clone(),
        today: creso_pilot::routine::next_run::local_date(now_secs, &jiff::tz::TimeZone::system())
            .unwrap_or(CivilDate {
                year: 2026,
                month: 1,
                day: 1,
            }),
        now_secs,
        now_ms: now.as_millis(),
        twelve_hour: crate::routines::twelve_hour(cx),
        config,
    }
}

fn live_routines(project: &Path, cx: &App) -> Option<Vec<creso_pilot::routine::Routine>> {
    RoutinesHub::get(project, cx)
        .and_then(|routines| routines.read(cx).loaded_routines().map(<[_]>::to_vec))
}

/// The catalog's extensions, one entry each: the newest version that runs here, else the newest.
fn catalog(ws: &CresoWorkspace) -> Option<Vec<CatalogEntry>> {
    let catalog = addon_catalog(ws)?;
    let mut entries: BTreeMap<&str, CatalogEntry> = BTreeMap::new();
    for release in catalog.releases() {
        let manifest = &release.manifest;
        let entry = CatalogEntry {
            id: manifest.id.clone(),
            name: manifest.name.clone(),
            version: manifest.version.to_string(),
            native: manifest.kind.is_native(),
            compatible: manifest.compatible(),
        };
        match entries.get(manifest.id.as_str()) {
            Some(known) if known.compatible || !entry.compatible => {}
            _ => {
                entries.insert(manifest.id.as_str(), entry);
            }
        }
    }
    Some(entries.into_values().collect())
}

/// Keys the installed extensions' MCP servers use in chats.
fn extension_mcp_keys(ws: &CresoWorkspace) -> Vec<String> {
    installed_addons(ws)
        .iter()
        .flat_map(|addon| {
            addon.manifest.mcp_servers.iter().map(|server| {
                creso_extensions::addons::mcp_servers::server_key(&addon.manifest.id, &server.id)
            })
        })
        .collect()
}

/// Why `caller` may not propose MCP servers now, `None` when it may.
fn mcp_refusal(caller: &CallerIdentity, config: &creso_core::AppConfig) -> Option<String> {
    if !config.agent_setup_mcp_servers {
        return Some(String::from(
            "Proposing MCP servers is turned off in Settings → Agents → Setup changes (Allow agents to propose MCP servers). Ask the user to add the server in Settings → MCP Servers instead.",
        ));
    }
    if !caller.access.propose_mcp {
        return Some(String::from(
            "This chat started before proposing MCP servers was turned on. It works in new chats.",
        ));
    }
    None
}

fn installed(ws: &CresoWorkspace) -> Vec<InstalledEntry> {
    installed_addons(ws)
        .iter()
        .map(|addon| InstalledEntry {
            id: addon.manifest.id.clone(),
            name: addon.manifest.name.clone(),
            enabled: addon.enabled,
            settings: addon.manifest.settings.clone(),
        })
        .collect()
}
