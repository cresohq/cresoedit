//! Everything validation reads, gathered once per proposal: the config and in-memory state from
//! the UI thread, and the files read on the socket worker before ([`DiskState`]).

use std::collections::BTreeMap;
use std::path::PathBuf;

use creso_agents::AgentProfilesConfig;
use creso_core::AppConfig;
use creso_extensions::addons::settings::SettingContribution;
use creso_pilot::PilotSettings;
use creso_pilot::routine::Routine;
use creso_pilot::routine::calendar::CivilDate;
use creso_projects::ProjectTask;

/// An extension of the official catalog.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct CatalogEntry {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) version: String,
    /// Runs as a program with the user's permissions.
    pub(crate) native: bool,
    pub(crate) compatible: bool,
}

/// An installed extension.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct InstalledEntry {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) enabled: bool,
    pub(crate) settings: Vec<SettingContribution>,
}

/// Project files read off the UI thread, each with the error that kept it from loading.
#[derive(Debug, Clone, Default)]
pub(crate) struct DiskState {
    /// The project's tasks (`.cresoedit/tasks.toml`).
    pub(crate) tasks: Option<Result<Vec<ProjectTask>, String>>,
    /// Names of the user snippets by snippet language id (`rust`), from `<language>.json`.
    pub(crate) snippets: BTreeMap<String, Vec<String>>,
    /// The project's Pilot settings (`None` inside when none are saved yet).
    pub(crate) pilot: Option<Result<Option<PilotSettings>, String>>,
    /// The project's routines.
    pub(crate) routines: Option<Result<Vec<Routine>, String>>,
}

/// Snapshot of the state a proposal is checked against.
#[derive(Debug, Clone)]
pub(crate) struct SetupContext {
    pub(crate) config: AppConfig,
    /// Ids of the themes that exist.
    pub(crate) theme_ids: Vec<String>,
    /// Ids of the customizable shortcut actions.
    pub(crate) shortcut_ids: Vec<&'static str>,
    /// Whether one keystroke (`cmd-shift-p`) parses.
    pub(crate) keystroke_ok: fn(&str) -> bool,
    /// The official extension catalog, `None` while it is not loaded.
    pub(crate) catalog: Option<Vec<CatalogEntry>>,
    pub(crate) installed: Vec<InstalledEntry>,
    /// Keys the installed extensions' MCP servers use in chats.
    pub(crate) extension_mcp_keys: Vec<String>,
    /// Why this chat may not propose MCP servers, `None` when it may.
    pub(crate) mcp_refusal: Option<String>,
    pub(crate) profiles: AgentProfilesConfig,
    /// The Pilot settings in memory (they win over the file).
    pub(crate) live_pilot: Option<PilotSettings>,
    /// The routines in memory (they win over the file).
    pub(crate) live_routines: Option<Vec<Routine>>,
    pub(crate) disk: DiskState,
    pub(crate) project_root: PathBuf,
    pub(crate) today: CivilDate,
    pub(crate) now_secs: i64,
    pub(crate) now_ms: u128,
    pub(crate) twelve_hour: bool,
}

impl SetupContext {
    /// The Pilot settings to change: in memory, else the file, else the defaults.
    pub(crate) fn pilot_settings(&self) -> Result<PilotSettings, String> {
        if let Some(live) = &self.live_pilot {
            return Ok(live.clone());
        }
        match &self.disk.pilot {
            Some(Ok(saved)) => Ok(saved.clone().unwrap_or_default()),
            Some(Err(err)) => Err(format!("Could not read the Pilot settings: {err}")),
            None => Ok(PilotSettings::default()),
        }
    }

    /// The routines of the project: in memory, else the file.
    pub(crate) fn routines(&self) -> Result<&[Routine], String> {
        if let Some(live) = &self.live_routines {
            return Ok(live);
        }
        match &self.disk.routines {
            Some(Ok(routines)) => Ok(routines),
            Some(Err(err)) => Err(format!("Could not read the routines: {err}")),
            None => Ok(&[]),
        }
    }

    /// The project's tasks.
    pub(crate) fn tasks(&self) -> Result<&[ProjectTask], String> {
        match &self.disk.tasks {
            Some(Ok(tasks)) => Ok(tasks),
            Some(Err(err)) => Err(format!("Could not read the tasks file: {err}")),
            None => Ok(&[]),
        }
    }
}
