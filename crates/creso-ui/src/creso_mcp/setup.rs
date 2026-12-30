//! Setup tools of the built-in MCP server: `get_settings`, `open_settings`, and
//! `propose_changes`.
//!
//! The project files a call needs (tasks, snippets, Pilot settings, routines) are read on the
//! background executor first.

use std::path::Path;

use creso_agents::creso_mcp::model::CallerIdentity;
use creso_agents::creso_mcp::setup::{
    ChangeOutcome, ChangeRequest, ChangeStatus, TOOL_GET_SETTINGS, TOOL_OPEN_SETTINGS,
    outcomes_json, parse_changes, proposal_reason,
};
use creso_chats_client::copy::ChatsCopy;
use creso_chats_client::protocol::SetupAnswer;
use creso_core::snippets::{load_user_snippets, user_snippets_dir};
use creso_kit::{App, Task};
use creso_pilot::PilotStore;
use creso_ui_agents::chats;
use serde_json::Value;

use super::{Answer, encoded};
use crate::agent_setup::DiskState;

/// Changes an agent proposes, with the project files they need.
pub(crate) struct ProposalQuery {
    pub(crate) id: String,
    pub(crate) caller: CallerIdentity,
    pub(crate) requests: Vec<Result<ChangeRequest, String>>,
    pub(crate) reason: Option<String>,
    pub(crate) disk: DiskState,
}

/// Which project files a call needs.
#[derive(Debug, Clone, Copy, Default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent flags, one per project file"
)]
struct DiskNeeds {
    tasks: bool,
    snippets: bool,
    pilot: bool,
    routines: bool,
}

impl DiskNeeds {
    fn for_section(section: Option<&str>) -> Self {
        Self {
            tasks: section == Some("tasks"),
            snippets: section == Some("snippets"),
            pilot: section == Some("pilot"),
            routines: section == Some("routines"),
        }
    }

    fn for_requests(requests: &[Result<ChangeRequest, String>]) -> Self {
        let mut needs = Self::default();
        for request in requests.iter().flatten() {
            match request {
                ChangeRequest::Task { .. } => needs.tasks = true,
                ChangeRequest::Snippet { .. } => needs.snippets = true,
                ChangeRequest::Pilot { .. } => needs.pilot = true,
                ChangeRequest::Routine { .. } => needs.routines = true,
                _ => {}
            }
        }
        needs
    }
}

/// Reads the project files in `needs`. Runs on the background executor.
#[expect(clippy::disallowed_methods, reason = "runs on the background executor")]
fn read_disk(project_root: &Path, needs: DiskNeeds) -> DiskState {
    let canonical =
        std::fs::canonicalize(project_root).unwrap_or_else(|_| project_root.to_path_buf());
    let store = || PilotStore::for_project(&canonical);
    let mut disk = DiskState::default();
    if needs.tasks {
        disk.tasks =
            Some(creso_projects::tasks::load_tasks(project_root).map_err(|err| err.to_string()));
    }
    if needs.snippets {
        for snippet in load_user_snippets(&user_snippets_dir()).snippets {
            let language = snippet
                .path
                .extension()
                .is_some_and(|ext| ext == "json")
                .then(|| snippet.path.file_stem())
                .flatten()
                .map(|stem| stem.to_string_lossy().into_owned());
            if let Some(language) = language {
                disk.snippets
                    .entry(language)
                    .or_default()
                    .push(snippet.name);
            }
        }
    }
    if needs.pilot {
        disk.pilot = Some(store().load_settings().map_err(|err| err.to_string()));
    }
    if needs.routines {
        disk.routines = Some(store().load_routines().map_err(|err| err.to_string()));
    }
    disk
}

pub(super) fn call(
    caller: CallerIdentity,
    tool: &str,
    arguments: &Value,
    cx: &mut App,
) -> Task<Answer> {
    match tool {
        TOOL_GET_SETTINGS => get_settings(caller, arguments, cx),
        TOOL_OPEN_SETTINGS => {
            let Some(section) = arguments.get("section").and_then(Value::as_str) else {
                return refused("`section` is required.");
            };
            let section = section.to_owned();
            let opened = crate::agent_setup::open_settings(&caller, &section, cx);
            Task::ready(opened.map(|()| format!("Opened Settings → {section}.")))
        }
        _ => Task::ready(Err(format!("Unknown tool: {tool}"))),
    }
}

fn refused(why: &str) -> Task<Answer> {
    Task::ready(Err(why.to_owned()))
}

fn get_settings(caller: CallerIdentity, arguments: &Value, cx: &App) -> Task<Answer> {
    let section = arguments.get("section").and_then(Value::as_str);
    let section = section.map(ToOwned::to_owned);
    let keys = arguments.get("keys").and_then(Value::as_array);
    let keys: Vec<String> = keys.map_or_default(|keys| {
        let keys = keys.iter().filter_map(Value::as_str);
        keys.map(ToOwned::to_owned).collect()
    });
    let needs = DiskNeeds::for_section(section.as_deref());
    let project = caller.project_root.clone();
    let disk = cx
        .background_executor()
        .spawn(async move { read_disk(&project, needs) });
    cx.spawn(async move |cx| {
        let disk = disk.await;
        let settings = cx.update(|cx| {
            crate::agent_setup::settings(&caller, section.as_deref(), &keys, disk, cx)
        })?;
        encoded(&settings)
    })
}

/// Checks the changes an agent proposes and shows them as the proposal `id`.
pub(crate) fn show(
    id: String,
    caller: CallerIdentity,
    arguments: Value,
    cx: &App,
) -> Task<SetupAnswer> {
    if !caller.access.propose {
        let off = String::from("Proposing changes is turned off in Settings → Agents.");
        return Task::ready(SetupAnswer::Refused(off));
    }
    let ended = crate::agent_setup::ended_managers(cx);
    let project = caller.project_root.clone();
    let read = cx.background_executor().spawn(async move {
        let requests = parse_changes(&arguments)?;
        let disk = read_disk(&project, DiskNeeds::for_requests(&requests));
        Ok::<_, String>((requests, proposal_reason(&arguments), disk))
    });
    cx.spawn(async move |cx| {
        let (requests, reason, disk) = match read.await {
            Ok(read) => read,
            Err(why) => return SetupAnswer::Refused(why),
        };
        let query = ProposalQuery {
            id,
            caller,
            requests,
            reason,
            disk,
        };
        cx.update(|cx| {
            if crate::agent_setup::ended_managers(cx) != ended {
                return SetupAnswer::Gone;
            }
            crate::agent_setup::propose(query, cx)
        })
    })
}

/// What the agent reads about `outcomes`. An error only when nothing was applied: a refused MCP
/// server change does not hold back the rest, and the agent must not apply it twice.
pub(crate) fn results_text(outcomes: &[ChangeOutcome]) -> Answer {
    let text = encoded(&outcomes_json(outcomes))?;
    let any = |status| outcomes.iter().any(|outcome| outcome.status == status);
    if any(ChangeStatus::Invalid) && !any(ChangeStatus::Applied) {
        Err(text)
    } else {
        Ok(text)
    }
}

/// How the dialog names chat `chat_id`: `Claude Code · Set up Python`.
pub(crate) fn chat_label(chat_id: &str, cx: &App) -> String {
    let mut projects = chats::copy(cx).into_iter().flat_map(ChatsCopy::projects);
    let chat = projects.find_map(|(_, project)| project.chat_by_id(chat_id));
    chat.map_or_else(
        || String::from("An agent chat"),
        |chat| {
            let provider = chat.provider.display_name();
            match chat.title.trim() {
                "" => provider.to_owned(),
                title => format!("{provider} · {title}"),
            }
        },
    )
}
