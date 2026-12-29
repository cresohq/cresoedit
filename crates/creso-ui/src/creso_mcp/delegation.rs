//! Socket workers wait for delegation responses. The UI thread dispatches run operations
//! and schedules on-demand readiness checks on the background executor.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::mpsc;
use std::time::Duration;

use creso_agents::creso_mcp::DELEGATE_TIMEOUT_MARGIN_SECS;
use creso_agents::creso_mcp::delegation::{
    DelegationRequest, TOOL_LIST_DELEGATION_TARGETS, targets_json,
};
use creso_agents::creso_mcp::model::CallerIdentity;
use creso_agents::creso_mcp::protocol::ToolCallOutcome;
use creso_agents::delegation::{DelegationCall, probe_key};
use creso_core::agent_delegation::{AgentDelegationSettings, TIMEOUT_MINUTES_STEPS};
use creso_kit::App;
use creso_ui_agents::editor::AppChats as _;
use futures_util::{StreamExt as _, stream};
use serde_json::Value;

use super::{McpQuery, encode_json_outcome};
use crate::agent_registry::{AgentRegistry, normalize_workspace_path};
use crate::app_state::{AppState, SharedAgentProfiles};

/// A delegation tool call waiting for the UI thread.
pub(super) struct DelegationQuery {
    caller: CallerIdentity,
    /// None lists available targets without acting on a run.
    request: Option<DelegationRequest>,
    reply: mpsc::SyncSender<Result<Value, String>>,
}

/// Current delegation settings (defaults when the app state is not set up).
fn settings(cx: &App) -> AgentDelegationSettings {
    cx.try_global::<AppState>()
        .map_or_else(Default::default, |app| app.config.agent_delegation.clone())
}

/// How long the MCP bridge (and Codex) of a new session waits for one delegated run: the
/// longest time limit the settings offer. A limit raised later then needs no new session;
/// CresoEdit's own timer ends each run at the limit set when it started.
pub(super) fn timeout_secs() -> u64 {
    let minutes = TIMEOUT_MINUTES_STEPS.iter().copied().max().unwrap_or(60);
    u64::from(minutes).saturating_mul(60)
}

/// Longest any run can take before CresoEdit's own timer ends it, plus a margin.
fn longest_wait() -> Duration {
    Duration::from_secs(timeout_secs().saturating_add(DELEGATE_TIMEOUT_MARGIN_SECS))
}

/// Whether chat `chat_id` should get the delegation tools: delegation is on in Settings and
/// in the chat.
pub(crate) fn wanted(project: &Path, chat_id: &str, cx: &App) -> bool {
    settings(cx).is_active()
        && AgentRegistry::chat_delegation_enabled(project, chat_id, &cx.chats_ref())
}

/// Runs on a socket worker thread.
pub(super) fn handle_on_worker(
    query_tx: &async_channel::Sender<McpQuery>,
    caller: &CallerIdentity,
    tool: &str,
    arguments: &Value,
) -> ToolCallOutcome {
    if !caller.access.delegate {
        return ToolCallOutcome::Err(String::from("Delegation is not turned on for this chat."));
    }
    let request = if tool == TOOL_LIST_DELEGATION_TARGETS {
        None
    } else {
        match DelegationRequest::parse(tool, arguments) {
            Ok(request) => Some(request),
            Err(error) => return ToolCallOutcome::Err(error),
        }
    };
    let run_result = matches!(
        request,
        Some(DelegationRequest::Start(_) | DelegationRequest::Continue { .. })
    );
    let (reply, reply_rx) = mpsc::sync_channel(1);
    let query = DelegationQuery {
        caller: caller.clone(),
        request,
        reply,
    };
    if query_tx.send_blocking(McpQuery::Delegation(query)).is_err() {
        return shutting_down();
    }
    match reply_rx.recv_timeout(longest_wait()) {
        Err(_) => ToolCallOutcome::Err(String::from("Delegation ended without a result.")),
        Ok(Err(message)) => ToolCallOutcome::Err(message),
        Ok(Ok(value)) => {
            let outcome = encode_json_outcome(&value);
            let rejected = value.get("run_id").is_none();
            if (run_result || rejected)
                && matches!(
                    value.get("status").and_then(Value::as_str),
                    Some("failed" | "cancelled" | "timed_out")
                )
            {
                ToolCallOutcome::Err(outcome.text().to_owned())
            } else {
                outcome
            }
        }
    }
}

fn shutting_down() -> ToolCallOutcome {
    ToolCallOutcome::Err(String::from(
        "CresoEdit MCP server is disabled or shutting down.",
    ))
}

/// Runs on the UI thread.
pub(super) fn answer(query: DelegationQuery, cx: &mut App) {
    let DelegationQuery {
        caller,
        request,
        reply,
    } = query;
    let settings = settings(cx);
    if let Some(request) = request {
        AgentRegistry::delegate(
            DelegationCall {
                project: normalize_workspace_path(&caller.project_root),
                chat_id: caller.chat_id,
                request,
                settings,
                reply,
            },
            &mut cx.chats(),
        );
        return;
    }
    if !settings.is_active()
        || !AgentRegistry::chat_delegation_enabled(
            &caller.project_root,
            &caller.chat_id,
            &cx.chats_ref(),
        )
    {
        let _ = reply.try_send(Err(String::from("Delegation is turned off.")));
        return;
    }
    let targets = AgentRegistry::delegation_targets(&settings, &cx.chats_ref());
    let chat_provider =
        AgentRegistry::chat_provider(&caller.project_root, &caller.chat_id, &cx.chats_ref());
    let limits = AgentRegistry::target_problems(&cx.chats_ref());
    let binaries = cx
        .try_global::<SharedAgentProfiles>()
        .map_or_default(|profiles| profiles.config.custom_binaries.clone());
    let background = cx.background_executor().clone();
    let probe_targets = targets.clone();
    let probes = cx.background_executor().spawn(async move {
        // Several model choices may share the same CLI and account. Probe each once, with
        // bounded concurrency even if all allowed targets use different profiles.
        let accounts: BTreeMap<_, _> = probe_targets
            .iter()
            .map(|target| (probe_key(target), target.clone()))
            .collect();
        stream::iter(accounts)
            .map(|(key, target)| {
                let binary = binaries.get(&target.provider).cloned();
                let cwd = caller.cwd.clone();
                background
                    .spawn(async move { (key, target.readiness_problem(binary.as_deref(), &cwd)) })
            })
            .buffered(4)
            .collect::<BTreeMap<_, _>>()
            .await
    });
    cx.spawn(async move |cx| {
        let problems = probes.await;
        // A fresh probe result wins; otherwise a known usage limit marks the target not ready.
        let listing = targets_json(&targets, &settings, chat_provider, |target| {
            problems
                .get(&probe_key(target))
                .cloned()
                .flatten()
                .or_else(|| limits.limit(target))
        });
        let _ = reply.try_send(Ok(listing));
        cx.update(|cx| {
            AgentRegistry::record_target_readiness(problems.into_iter().collect(), &mut cx.chats());
        });
    })
    .detach();
}
