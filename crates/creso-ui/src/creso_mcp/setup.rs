//! Setup tools of the built-in MCP server: `get_settings`, `open_settings`, and
//! `propose_changes`.
//!
//! A socket worker reads the call and the project files it needs (tasks, snippets, Pilot
//! settings, routines) off the UI thread, then asks the UI thread to answer. A proposal's
//! answer arrives once the user decided in the dialog and the applied changes are done.

use std::path::Path;
use std::sync::mpsc;
use std::time::Duration;

use creso_agents::creso_mcp::PROPOSAL_WAIT_SECS;
use creso_agents::creso_mcp::model::CallerIdentity;
use creso_agents::creso_mcp::protocol::ToolCallOutcome;
use creso_agents::creso_mcp::setup::{
    ChangeOutcome, ChangeRequest, ChangeStatus, TOOL_GET_SETTINGS, TOOL_OPEN_SETTINGS,
    TOOL_PROPOSE_CHANGES, outcomes_json, parse_changes, proposal_reason,
};
use creso_agents::creso_mcp::transport::SOCKET_IO_TIMEOUT;
use creso_chats_client::copy::ChatsCopy;
use creso_core::snippets::{load_user_snippets, user_snippets_dir};
use creso_kit::App;
use creso_pilot::PilotStore;
use creso_ui_agents::chats;
use serde_json::Value;

use super::{McpQuery, encode_json_outcome};
use crate::agent_setup::DiskState;

/// A setup tool call waiting for the UI thread.
pub(crate) enum SetupQuery {
    GetSettings {
        caller: CallerIdentity,
        section: Option<String>,
        keys: Vec<String>,
        disk: DiskState,
        reply: mpsc::SyncSender<Result<Value, String>>,
    },
    OpenSettings {
        caller: CallerIdentity,
        section: String,
        reply: mpsc::SyncSender<Result<(), String>>,
    },
    Propose {
        caller: CallerIdentity,
        requests: Vec<Result<ChangeRequest, String>>,
        reason: Option<String>,
        disk: DiskState,
        reply: mpsc::SyncSender<Result<Vec<ChangeOutcome>, String>>,
    },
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

/// Reads the project files in `needs`. Runs on a socket worker thread.
#[expect(
    clippy::disallowed_methods,
    reason = "runs on a background socket worker thread"
)]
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

/// Runs on a socket worker thread.
pub(super) fn handle_on_worker(
    query_tx: &async_channel::Sender<McpQuery>,
    caller: &CallerIdentity,
    tool: &str,
    arguments: &Value,
) -> ToolCallOutcome {
    match tool {
        TOOL_GET_SETTINGS => {
            let section = arguments
                .get("section")
                .and_then(Value::as_str)
                .map(ToOwned::to_owned);
            let keys = arguments
                .get("keys")
                .and_then(Value::as_array)
                .map_or_default(|keys| {
                    keys.iter()
                        .filter_map(Value::as_str)
                        .map(ToOwned::to_owned)
                        .collect()
                });
            let disk = read_disk(
                &caller.project_root,
                DiskNeeds::for_section(section.as_deref()),
            );
            let (reply, reply_rx) = mpsc::sync_channel(1);
            let query = SetupQuery::GetSettings {
                caller: caller.clone(),
                section,
                keys,
                disk,
                reply,
            };
            ask(query_tx, query, &reply_rx, SOCKET_IO_TIMEOUT)
                .map_or_else(ToolCallOutcome::Err, |value| encode_json_outcome(&value))
        }
        TOOL_OPEN_SETTINGS => {
            let Some(section) = arguments.get("section").and_then(Value::as_str) else {
                return ToolCallOutcome::Err(String::from("`section` is required."));
            };
            let (reply, reply_rx) = mpsc::sync_channel(1);
            let query = SetupQuery::OpenSettings {
                caller: caller.clone(),
                section: section.to_owned(),
                reply,
            };
            ask(query_tx, query, &reply_rx, SOCKET_IO_TIMEOUT)
                .map_or_else(ToolCallOutcome::Err, |()| {
                    ToolCallOutcome::Ok(format!("Opened Settings → {section}."))
                })
        }
        TOOL_PROPOSE_CHANGES => {
            if !caller.access.propose {
                return ToolCallOutcome::Err(String::from(
                    "Proposing changes is turned off in Settings → Agents.",
                ));
            }
            let requests = match parse_changes(arguments) {
                Ok(requests) => requests,
                Err(error) => return ToolCallOutcome::Err(error),
            };
            let disk = read_disk(&caller.project_root, DiskNeeds::for_requests(&requests));
            let (reply, reply_rx) = mpsc::sync_channel(1);
            let query = SetupQuery::Propose {
                caller: caller.clone(),
                requests,
                reason: proposal_reason(arguments),
                disk,
                reply,
            };
            match ask(
                query_tx,
                query,
                &reply_rx,
                Duration::from_secs(PROPOSAL_WAIT_SECS),
            ) {
                Ok(outcomes) => {
                    let text = encode_json_outcome(&outcomes_json(&outcomes));
                    // An error only when nothing was applied: a refused MCP server change
                    // does not hold back the rest, and the agent must not apply it twice.
                    let refused = outcomes
                        .iter()
                        .any(|outcome| outcome.status == ChangeStatus::Invalid)
                        && !outcomes
                            .iter()
                            .any(|outcome| outcome.status == ChangeStatus::Applied);
                    if refused {
                        ToolCallOutcome::Err(text.text().to_owned())
                    } else {
                        text
                    }
                }
                Err(error) => ToolCallOutcome::Err(error),
            }
        }
        _ => ToolCallOutcome::Err(format!("Unknown tool: {tool}")),
    }
}

/// Sends `query` to the UI thread and waits up to `wait` for its answer.
fn ask<T>(
    query_tx: &async_channel::Sender<McpQuery>,
    query: SetupQuery,
    reply_rx: &mpsc::Receiver<Result<T, String>>,
    wait: Duration,
) -> Result<T, String> {
    if query_tx
        .send_blocking(McpQuery::Setup(Box::new(query)))
        .is_err()
    {
        return Err(String::from(
            "CresoEdit MCP server is disabled or shutting down.",
        ));
    }
    match reply_rx.recv_timeout(wait) {
        Ok(answer) => answer,
        Err(mpsc::RecvTimeoutError::Timeout) => {
            Err(String::from("Timed out waiting for CresoEdit."))
        }
        Err(mpsc::RecvTimeoutError::Disconnected) => Err(String::from(
            "CresoEdit's settings tools are turned off in Settings.",
        )),
    }
}

/// Runs on the UI thread.
pub(super) fn answer(query: SetupQuery, cx: &mut App) {
    crate::agent_setup::answer(query, cx);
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
