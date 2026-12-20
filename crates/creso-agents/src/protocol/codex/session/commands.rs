//! Codex slash commands: built-in commands backed by app-server RPCs and skills from
//! `skills/list`, sent as structured skill input.
//!
//! The Codex TUI's own slash commands are not part of the app-server protocol, so CresoEdit
//! advertises the ones it can run itself.

#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use async_channel::Sender;
use serde_json::{Value, json};
use tracing::debug;

use super::{CodexSessionState, codex_approval_policy, codex_sandbox_policy, rewind, title};
use crate::hub::{SessionLaunchSpec, format_prompt_with_attachments};
use crate::protocol::jsonrpc::JsonRpcProcess;
use crate::{AgentCommand, AgentEvent, ContextAttachment, LocalSessionId};

const RPC_TIMEOUT: Duration = Duration::from_secs(20);
const SKILLS_TIMEOUT: Duration = Duration::from_secs(8);

const COMPACT: &str = "compact";
const REVIEW: &str = "review";

/// Commands CresoEdit runs through dedicated app-server requests.
fn builtin_commands() -> [AgentCommand; 2] {
    [
        AgentCommand {
            name: String::from(COMPACT),
            description: String::from("Summarize the conversation to free up context"),
            input_hint: None,
        },
        AgentCommand {
            name: String::from(REVIEW),
            description: String::from(
                "Review uncommitted changes, or what you describe after /review",
            ),
            input_hint: None,
        },
    ]
}

/// A skill reported by `skills/list`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct CodexSkill {
    name: String,
    description: String,
    path: String,
}

/// Skills known to this session and the command list last sent to the UI.
#[derive(Debug, Default)]
pub(super) struct CodexCommands {
    skill_paths: HashMap<String, String>,
    advertised: Option<Arc<[AgentCommand]>>,
}

impl CodexCommands {
    /// Re-reads the workspace skills and emits the command list when it changed.
    pub(super) fn refresh(
        &mut self,
        local_id: LocalSessionId,
        rpc: &JsonRpcProcess,
        cwd: &Path,
        force_reload: bool,
        event_tx: &Sender<AgentEvent>,
    ) {
        let params =
            json!({ "cwds": [crate::remote::protocol_cwd(cwd)], "forceReload": force_reload });
        let skills = match rpc.call("skills/list", &params, SKILLS_TIMEOUT) {
            Ok(value) => parse_skills(&value),
            Err(err) => {
                debug!(error = %err, "Codex skills/list failed; offering built-in commands only");
                Vec::new()
            }
        };
        let commands: Arc<[AgentCommand]> = command_list(&skills).into();
        self.skill_paths = skills
            .into_iter()
            .map(|skill| (skill.name, skill.path))
            .collect();
        if self.advertised.as_ref() != Some(&commands) {
            self.advertised = Some(Arc::clone(&commands));
            let _ = event_tx.send_blocking(AgentEvent::CommandsUpdated { local_id, commands });
        }
    }
}

/// Built-ins first, then enabled skills whose names do not shadow a built-in.
fn command_list(skills: &[CodexSkill]) -> Vec<AgentCommand> {
    let mut commands = builtin_commands().to_vec();
    for skill in skills {
        if !commands.iter().any(|command| command.name == skill.name) {
            commands.push(AgentCommand {
                name: skill.name.clone(),
                description: skill.description.clone(),
                input_hint: None,
            });
        }
    }
    commands
}

fn parse_skills(value: &Value) -> Vec<CodexSkill> {
    let entries = value.get("data").and_then(Value::as_array);
    entries
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.get("skills").and_then(Value::as_array))
        .flatten()
        .filter(|skill| skill.get("enabled").and_then(Value::as_bool) != Some(false))
        .filter_map(parse_skill)
        .collect()
}

fn parse_skill(skill: &Value) -> Option<CodexSkill> {
    let name = skill.get("name")?.as_str()?.trim();
    let path = skill.get("path")?.as_str()?.trim();
    if !AgentCommand::is_valid_name(name) || path.is_empty() {
        return None;
    }
    let description = [
        skill.pointer("/interface/shortDescription"),
        skill.get("shortDescription"),
        skill.get("description"),
    ]
    .into_iter()
    .flatten()
    .filter_map(Value::as_str)
    .find_map(|text| text.lines().map(str::trim).find(|line| !line.is_empty()))
    .unwrap_or_default();
    Some(CodexSkill {
        name: name.to_owned(),
        description: description.to_owned(),
        path: path.to_owned(),
    })
}

/// How a prompt is sent to Codex.
#[derive(Debug, PartialEq, Eq)]
enum Invocation<'a> {
    Compact,
    /// `review/start`; empty instructions review the uncommitted changes.
    Review(&'a str),
    Skill {
        name: &'a str,
        path: &'a str,
    },
    Plain,
}

/// Splits a leading `/name` from the prompt, returning the name and the rest.
fn leading_command(prompt: &str) -> Option<(&str, &str)> {
    let rest = prompt.strip_prefix('/')?;
    let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
    let name = rest.get(..end)?;
    AgentCommand::is_valid_name(name).then(|| (name, rest.get(end..).unwrap_or_default()))
}

fn classify<'a>(text: &'a str, skill_paths: &'a HashMap<String, String>) -> Invocation<'a> {
    match leading_command(text) {
        Some((COMPACT, _)) => Invocation::Compact,
        Some((REVIEW, rest)) => Invocation::Review(rest.trim()),
        Some((name, _)) => {
            skill_paths
                .get_key_value(name)
                .map_or(Invocation::Plain, |(name, path)| Invocation::Skill {
                    name,
                    path,
                })
        }
        None => Invocation::Plain,
    }
}

fn review_target(instructions: &str) -> Value {
    if instructions.is_empty() {
        json!({ "type": "uncommittedChanges" })
    } else {
        json!({ "type": "custom", "instructions": instructions })
    }
}

/// Codex mentions a skill as `$name` in the text next to the structured skill input.
fn skill_text(text: &str) -> String {
    text.strip_prefix('/')
        .map_or_else(|| text.to_owned(), |rest| format!("${rest}"))
}

fn image_inputs(attachments: &[ContextAttachment]) -> impl Iterator<Item = Value> + '_ {
    attachments.iter().filter_map(|attachment| {
        let image = attachment.image.as_ref()?;
        let url = format!("data:{};base64,{}", image.mime_type, image.data);
        Some(json!({ "type": "image", "url": url }))
    })
}

/// The `UserInput` items of a skill or plain prompt. Built-in commands need their own request.
fn user_input(
    invocation: &Invocation<'_>,
    text: &str,
    attachments: &[ContextAttachment],
) -> Vec<Value> {
    let mut input = Vec::new();
    match invocation {
        Invocation::Skill { name, path } => {
            input.push(json!({ "type": "skill", "name": name, "path": path }));
            input.push(json!({ "type": "text", "text": skill_text(text) }));
        }
        Invocation::Plain if !text.is_empty() => {
            input.push(json!({ "type": "text", "text": text }));
        }
        Invocation::Plain | Invocation::Compact | Invocation::Review(_) => {}
    }
    input.extend(image_inputs(attachments));
    input
}

/// The `turn/steer` input for a prompt, the same items `turn/start` gets. `None` for `/compact`
/// and `/review`, which start a turn of their own.
pub(super) fn steer_input(
    commands: &CodexCommands,
    prompt: &str,
    attachments: &[ContextAttachment],
) -> Option<Vec<Value>> {
    let text = format_prompt_with_attachments(prompt, attachments);
    match classify(&text, &commands.skill_paths) {
        Invocation::Compact | Invocation::Review(_) => None,
        invocation => Some(user_input(&invocation, &text, attachments)),
    }
}

/// Sends a composer prompt: runs a built-in command, invokes a skill, or starts a plain turn.
pub(super) fn send_prompt(
    local_id: LocalSessionId,
    spec: &SessionLaunchSpec,
    rpc: &JsonRpcProcess,
    state: &mut CodexSessionState,
    prompt: &str,
    attachments: &[ContextAttachment],
    event_tx: &Sender<AgentEvent>,
) {
    let text = format_prompt_with_attachments(prompt, attachments);
    let input = match classify(&text, &state.commands.skill_paths) {
        Invocation::Compact => {
            let params = json!({ "threadId": state.thread_id });
            return start_special_turn(
                local_id,
                rpc,
                state,
                "thread/compact/start",
                &params,
                event_tx,
            );
        }
        Invocation::Review(instructions) => {
            let params = json!({
                "threadId": state.thread_id,
                "target": review_target(instructions),
                "delivery": "inline",
            });
            return start_special_turn(local_id, rpc, state, "review/start", &params, event_tx);
        }
        invocation => user_input(&invocation, &text, attachments),
    };
    send_turn_start(local_id, rpc, state, &input, event_tx);
    if state.active_turn_id.is_some()
        && !state.title_requested
        && !prompt.trim().is_empty()
        && state.thread_id != "default-thread"
    {
        state.title_requested = true;
        // The title follows what the user wrote, not CresoEdit's hidden delegation note.
        let prompt = crate::creso_mcp::delegation::strip_note(prompt);
        title::generate_async(local_id, spec, rpc, state, prompt, event_tx);
    }
}

/// Starts a turn through a dedicated request (`thread/compact/start`, `review/start`).
fn start_special_turn(
    local_id: LocalSessionId,
    rpc: &JsonRpcProcess,
    state: &mut CodexSessionState,
    method: &str,
    params: &Value,
    event_tx: &Sender<AgentEvent>,
) {
    state.active_turn_id = None;
    state.turn_edits = rewind::TurnEdits::default();
    let result = rpc.call(method, params, RPC_TIMEOUT);
    record_turn_start(local_id, state, method, result, event_tx);
}

fn send_turn_start(
    local_id: LocalSessionId,
    rpc: &JsonRpcProcess,
    state: &mut CodexSessionState,
    input: &[Value],
    event_tx: &Sender<AgentEvent>,
) {
    state.active_turn_id = None;
    state.turn_edits = rewind::TurnEdits::default();
    let mut params = json!({
        "threadId": state.thread_id,
        "input": input,
        "approvalPolicy": codex_approval_policy(state.access),
        "sandboxPolicy": codex_sandbox_policy(
            &state.cwd,
            state.network_access,
            state.access,
        ),
    });
    if let Some(obj) = params.as_object_mut() {
        if !state.selected_model.is_empty() {
            obj.insert(
                String::from("model"),
                Value::String(state.selected_model.clone()),
            );
        }
        if !state.selected_effort.is_empty() {
            obj.insert(
                String::from("effort"),
                Value::String(state.selected_effort.clone()),
            );
        }
    }
    let result = rpc.call("turn/start", &params, RPC_TIMEOUT);
    record_turn_start(local_id, state, "turn/start", result, event_tx);
}

fn record_turn_start(
    local_id: LocalSessionId,
    state: &mut CodexSessionState,
    method: &str,
    result: Result<Value, crate::AgentError>,
    event_tx: &Sender<AgentEvent>,
) {
    match result {
        Ok(res) => {
            state.active_turn_id = res
                .get("turn")
                .and_then(|t| t.get("id"))
                .or_else(|| res.get("turnId"))
                .and_then(Value::as_str)
                .map(ToOwned::to_owned);
        }
        Err(err) => {
            let _ = event_tx.send_blocking(AgentEvent::Error {
                local_id,
                message: format!("Codex {method} failed: {err}"),
            });
            let _ = event_tx.send_blocking(AgentEvent::TurnCompleted {
                local_id,
                stop_reason: Some(String::from("error")),
            });
        }
    }
}
