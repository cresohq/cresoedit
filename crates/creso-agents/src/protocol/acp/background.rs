//! Background work that outlives a prompt turn, as the Claude ACP adapter reports it.
//!
//! - `async_task_*` session updates (AIR `asyncTasks` capability): background shell commands,
//!   monitors, and the "turn" task that marks a turn Claude Code started on its own.
//! - `ScheduleWakeup` tool calls: a wake-up the agent set for itself.
//!
//! Other agents' background shell commands are read from their own tool calls ([`shells`]), and
//! Grok Build's from its own task notifications ([`grok`]).

mod grok;
mod output;
mod shells;

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

pub(super) use self::grok::{
    GrokTaskTracker, TASK_BACKGROUNDED_METHOD, TASK_COMPLETED_METHOD, TASK_KILL_METHOD,
};
use self::output::{OUTPUT_SUFFIX, output_file_field, task_output_paths};
pub(super) use self::shells::ShellTaskTracker;
use super::mapping::acp_update_kind;
use super::subagents::{claude_raw_messages, copilot_client_meta};
use crate::mcp::acp_mcp_servers;
use crate::{
    AutonomousTurnCause, BackgroundTask, BackgroundTaskState, McpServer, ProviderId,
    ScheduledWakeup, ToolCallInfo, ToolCallStatus, WakeupChange,
};

/// Method that stops one async task, including the task of an autonomous turn.
pub(super) const ASYNC_TASK_STOP_METHOD: &str = "_session/async_task/stop";

/// Task type of the task that stands for a turn the agent started without a prompt.
const AUTONOMOUS_TURN_TASK_TYPE: &str = "turn";

/// Claude Code's tool that schedules a wake-up.
const SCHEDULE_WAKEUP_TOOL: &str = "ScheduleWakeup";

/// Claude Code's shell tool, whose result names the output file of a background command.
const BASH_TOOL: &str = "Bash";

/// Most output files kept for tasks that were not announced yet.
const MAX_UNCLAIMED_OUTPUTS: usize = 32;

/// Client capabilities sent in ACP `initialize`.
///
/// The Claude adapter publishes background tasks and agent-started turns only to a client that
/// declares the AIR `asyncTasks` capability (`_meta.jetbrains.air`), and Copilot its subagent
/// events only to one that names them. Next-message suggestions (`session.promptSuggestions`) are
/// declared only when turned on and the provider supports them.
pub(super) fn acp_client_capabilities(provider: ProviderId, prompt_suggestions: bool) -> Value {
    let mut capabilities = json!({ "fs": { "readTextFile": false, "writeTextFile": false } });
    if let Some(object) = capabilities.as_object_mut() {
        if prompt_suggestions && provider.supports_prompt_suggestions() {
            object.insert(String::from("session"), json!({ "promptSuggestions": {} }));
        }
        let meta = match provider {
            ProviderId::Claude => Some(json!({
                "jetbrains": { "air": { "version": 1, "capabilities": ["asyncTasks"] } }
            })),
            ProviderId::Copilot => Some(copilot_client_meta()),
            _ => None,
        };
        if let Some(meta) = meta {
            object.insert(String::from("_meta"), meta);
        }
    }
    capabilities
}

/// Appended to Claude Code's system prompt: a wake-up set as a fallback for a background task
/// otherwise fires (and keeps the chat busy) long after the task is done.
pub(super) const WAKEUP_FALLBACK_INSTRUCTION: &str = "If you schedule a wake-up (ScheduleWakeup) only as a fallback while you wait for background work (for example \"in 30 minutes or when the task finishes\"), cancel it with ScheduleWakeup `stop: true` as soon as that work is done and the wake-up is no longer needed. Keep a wake-up only when you still need it.";

/// `session/new` and `session/load` parameters for `cwd`.
///
/// For Claude they append [`WAKEUP_FALLBACK_INSTRUCTION`] to the system prompt through the
/// adapter's `_meta.systemPrompt` extension; a loaded session gets it again, as the adapter
/// starts a new Claude Code process for it. They also ask for the messages that tell when a
/// subagent starts and ends. A `oneshot` Claude session (commit message, inline
/// edit) also turns off Claude Code's built-in tools (`_meta.disableBuiltInTools`), so it can
/// neither write files nor run commands, and gets no MCP servers.
pub(super) fn acp_session_params(
    provider: ProviderId,
    cwd: &str,
    session_id: Option<&str>,
    oneshot: bool,
    prompt_suggestions: bool,
    mcp_servers: &[McpServer],
) -> Value {
    let servers = if oneshot { &[] } else { mcp_servers };
    let mut params = json!({ "cwd": cwd, "mcpServers": acp_mcp_servers(servers) });
    if let Some(object) = params.as_object_mut() {
        if let Some(id) = session_id {
            object.insert(String::from("sessionId"), json!(id));
        }
        if provider == ProviderId::Claude {
            let mut meta = json!({ "systemPrompt": { "append": WAKEUP_FALLBACK_INSTRUCTION } });
            if let Some(meta) = meta.as_object_mut() {
                let mut claude_code = serde_json::Map::new();
                if oneshot {
                    meta.insert(String::from("disableBuiltInTools"), json!(true));
                } else {
                    claude_code.insert(
                        String::from("emitRawSDKMessages"),
                        json!(claude_raw_messages()),
                    );
                }
                // `_meta.jetbrains.air` makes `claude-agent-acp` turn on SDK prompt suggestions
                // unless explicitly turned off here.
                if oneshot || !prompt_suggestions {
                    claude_code.insert(
                        String::from("options"),
                        json!({ "promptSuggestions": false }),
                    );
                }
                meta.insert(String::from("claudeCode"), Value::Object(claude_code));
            }
            object.insert(String::from("_meta"), meta);
        }
    }
    params
}

/// Appends `instructions` (the launch spec's system instructions) to a Claude session's system
/// prompt in `params` from [`acp_session_params`]. Other providers have no such channel here.
pub(super) fn append_system_instructions(
    params: &mut Value,
    provider: ProviderId,
    instructions: Option<&str>,
) {
    let Some(instructions) = instructions.filter(|text| !text.trim().is_empty()) else {
        return;
    };
    if provider != ProviderId::Claude {
        return;
    }
    if let Some(append) = params.pointer_mut("/_meta/systemPrompt/append") {
        let joined = format!("{}\n\n{instructions}", append.as_str().unwrap_or_default());
        *append = Value::String(joined);
    }
}

/// What an `async_task_*` update means for the chat.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum AsyncTaskEvent {
    /// A background task started or changed.
    Task(BackgroundTask),
    /// The agent works without a prompt of ours (or names a more precise cause).
    TurnStarted(AutonomousTurnCause),
    /// The agent-started turn ended.
    TurnEnded(BackgroundTaskState),
}

/// Folds `async_task_*` updates into whole task snapshots.
#[derive(Debug, Default)]
pub(super) struct AsyncTaskTracker {
    tasks: HashMap<String, BackgroundTask>,
    autonomous_turn: Option<String>,
    /// Output files named in `Bash` results before their task was announced, oldest first.
    unclaimed_outputs: VecDeque<(String, PathBuf)>,
}

impl AsyncTaskTracker {
    /// Applies one session update; returns `None` for other updates or nothing new.
    pub(super) fn apply(&mut self, update: &Value) -> Option<AsyncTaskEvent> {
        let kind = acp_update_kind(update);
        if !kind.starts_with("async_task_") {
            return None;
        }
        let id = string_field(update, "asyncTaskId")?;
        match kind {
            "async_task_spawned" => Some(self.spawned(id, update)),
            "async_task_progress" => self.progress(&id, update),
            "async_task_state_update" => {
                let state = BackgroundTaskState::parse(&string_field(update, "state")?)?;
                self.state_changed(&id, state, update)
            }
            _ => None,
        }
    }

    /// Task ID of the agent-started turn that runs now.
    pub(super) fn autonomous_turn(&self) -> Option<&str> {
        self.autonomous_turn.as_deref()
    }

    fn spawned(&mut self, id: String, update: &Value) -> AsyncTaskEvent {
        let description = string_field(update, "description").unwrap_or_default();
        let kind = string_field(update, "taskType").unwrap_or_default();
        if kind == AUTONOMOUS_TURN_TASK_TYPE {
            self.autonomous_turn = Some(id);
            return AsyncTaskEvent::TurnStarted(AutonomousTurnCause::from_description(Some(
                &description,
            )));
        }
        let unclaimed = self.take_unclaimed_output(&id);
        let task = BackgroundTask {
            id: id.clone(),
            name: string_field(update, "name").unwrap_or_else(|| description.clone()),
            kind,
            description,
            can_stop: update
                .get("canStop")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            state: BackgroundTaskState::Running,
            output_file: output_file_field(update).or(unclaimed),
        };
        self.tasks.insert(id, task.clone());
        AsyncTaskEvent::Task(task)
    }

    fn progress(&mut self, id: &str, update: &Value) -> Option<AsyncTaskEvent> {
        let description = string_field(update, "description");
        if self.autonomous_turn.as_deref() == Some(id) {
            return description.map(|description| {
                AsyncTaskEvent::TurnStarted(AutonomousTurnCause::from_description(Some(
                    &description,
                )))
            });
        }
        let task = self.tasks.get_mut(id)?;
        let output_changed = merge_output_file(task, update);
        let renamed = match description {
            Some(description) if task.description != description => {
                task.name.clone_from(&description);
                task.description = description;
                true
            }
            _ => false,
        };
        (output_changed || renamed).then(|| AsyncTaskEvent::Task(task.clone()))
    }

    fn state_changed(
        &mut self,
        id: &str,
        state: BackgroundTaskState,
        update: &Value,
    ) -> Option<AsyncTaskEvent> {
        if self.autonomous_turn.as_deref() == Some(id) {
            if !state.is_terminal() {
                return None;
            }
            self.autonomous_turn = None;
            return Some(AsyncTaskEvent::TurnEnded(state));
        }
        if state.is_terminal() {
            self.take_unclaimed_output(id);
            let mut task = self.tasks.remove(id)?;
            task.state = state;
            return Some(AsyncTaskEvent::Task(task));
        }
        let task = self.tasks.get_mut(id)?;
        let output_changed = merge_output_file(task, update);
        if task.state == state && !output_changed {
            return None;
        }
        task.state = state;
        Some(AsyncTaskEvent::Task(task.clone()))
    }

    /// Reads the output files of background commands from a completed `Bash` result.
    ///
    /// Claude Code names the file there; older adapters do not put it on the task updates.
    /// Returns the tasks that learned their output file.
    pub(super) fn observe_tool_result(
        &mut self,
        update: &Value,
        tool: &ToolCallInfo,
    ) -> Vec<AsyncTaskEvent> {
        if tool.status != ToolCallStatus::Completed
            || tool_name(update).is_some_and(|name| name != BASH_TOOL)
        {
            return Vec::new();
        }
        // Most results name no output file: check without copying their text.
        let mut mentions_output = false;
        for_each_result_text(update, |piece| {
            mentions_output |= piece.contains(OUTPUT_SUFFIX);
        });
        if !mentions_output {
            return Vec::new();
        }
        let mut events = Vec::new();
        for (task_id, path) in task_output_paths(&tool_result_text(update)) {
            match self.tasks.get_mut(&task_id) {
                Some(task) if task.output_file.is_none() => {
                    task.output_file = Some(path);
                    events.push(AsyncTaskEvent::Task(task.clone()));
                }
                Some(_) => {}
                None => self.remember_unclaimed_output(task_id, path),
            }
        }
        events
    }

    /// Keeps an output file until its task is announced; the oldest goes when full.
    fn remember_unclaimed_output(&mut self, task_id: String, path: PathBuf) {
        self.take_unclaimed_output(&task_id);
        if self.unclaimed_outputs.len() >= MAX_UNCLAIMED_OUTPUTS {
            self.unclaimed_outputs.pop_front();
        }
        self.unclaimed_outputs.push_back((task_id, path));
    }

    fn take_unclaimed_output(&mut self, task_id: &str) -> Option<PathBuf> {
        let index = self
            .unclaimed_outputs
            .iter()
            .position(|(id, _)| id == task_id)?;
        self.unclaimed_outputs.remove(index).map(|(_, path)| path)
    }
}

/// Takes the output file an update names, if it is new. Returns `true` when it changed.
fn merge_output_file(task: &mut BackgroundTask, update: &Value) -> bool {
    match output_file_field(update) {
        Some(path) if task.output_file.as_ref() != Some(&path) => {
            task.output_file = Some(path);
            true
        }
        _ => false,
    }
}

/// Stop reason reported for the end of an agent-started turn.
pub(super) const fn autonomous_stop_reason(state: BackgroundTaskState) -> &'static str {
    match state {
        BackgroundTaskState::Stopped => "cancelled",
        BackgroundTaskState::Failed => "error",
        BackgroundTaskState::Running
        | BackgroundTaskState::Paused
        | BackgroundTaskState::Completed => "end_turn",
    }
}

/// Follows `ScheduleWakeup` tool calls until they complete.
#[derive(Debug, Default)]
pub(super) struct WakeupTracker {
    /// Open `ScheduleWakeup` calls by tool call ID, with their input once known.
    calls: HashMap<String, Option<Value>>,
}

impl WakeupTracker {
    /// Observes one tool call update. Shows a `ScheduleWakeup` call as a compact wake-up row
    /// instead of the raw harness text, and returns the wake-up change when the call completes.
    pub(super) fn observe(
        &mut self,
        update: &Value,
        tool: &mut ToolCallInfo,
        now: SystemTime,
    ) -> Option<WakeupChange> {
        if tool_name(update) == Some(SCHEDULE_WAKEUP_TOOL) {
            self.calls.entry(tool.call_id.clone()).or_default();
        }
        let input = self.calls.get_mut(&tool.call_id)?;
        if let Some(raw) = update
            .get("rawInput")
            .or_else(|| update.get("raw_input"))
            .filter(|raw| raw.is_object())
        {
            *input = Some(raw.clone());
        }
        present_wakeup_call(tool, input.as_ref());
        match tool.status {
            ToolCallStatus::Completed => {
                let input = self.calls.remove(&tool.call_id).flatten();
                wakeup_change(input.as_ref(), &tool_result_text(update), now)
            }
            ToolCallStatus::Failed => {
                self.calls.remove(&tool.call_id);
                None
            }
            ToolCallStatus::Pending | ToolCallStatus::Running => None,
        }
    }
}

/// The wake-up a completed `ScheduleWakeup` call set, or its cancellation (`stop: true`).
///
/// The delay comes from the result (`… (in 1244s) …`) when it says so, otherwise from the
/// requested `delaySeconds`, clamped like Claude Code does. See [`wakeup_instant`] for how the
/// time is rounded so it never shows a minute early.
pub(super) fn wakeup_change(
    input: Option<&Value>,
    result_text: &str,
    now: SystemTime,
) -> Option<WakeupChange> {
    if input
        .and_then(|input| input.get("stop"))
        .and_then(Value::as_bool)
        == Some(true)
    {
        return Some(WakeupChange::Cancelled);
    }
    let reason = wakeup_reason(input).to_owned();
    if let Some(secs) = delay_from_result(result_text) {
        let at = wakeup_instant(
            now.checked_add(Duration::from_secs(secs))?,
            clock_seconds_from_result(result_text),
        );
        return Some(WakeupChange::Scheduled(ScheduledWakeup { at, reason }));
    }
    let delay = input?.get("delaySeconds").and_then(|delay| {
        delay
            .as_u64()
            .or_else(|| delay.as_f64().filter(|d| *d >= 0.0).map(f64_secs))
    })?;
    let mut wakeup = ScheduledWakeup::after(now, delay, reason);
    wakeup.at = wakeup_instant(wakeup.at, None);
    Some(WakeupChange::Scheduled(wakeup))
}

/// Seconds the result's clock time may lie away from `now + (in Ns)`.
///
/// Claude Code rounds `(in Ns)` down to whole seconds, and the call completes a moment after
/// it computed the delay.
const CLOCK_SNAP_SECS: u64 = 2;

/// The whole second the agent wakes up at, from the estimate `now + delay`.
///
/// The estimate is rounded up to a whole second, as `(in Ns)` drops the fraction: without that,
/// a wake-up at `16:24:00` lands at `16:23:59.x` and shows a minute early. When the result names
/// the clock time (`scheduled for 16:24:00`), the instant within [`CLOCK_SNAP_SECS`] whose
/// seconds match it wins. Its seconds do not depend on the time zone (zone offsets are whole
/// minutes), so this needs no time zone of the machine the agent runs on. A time this cannot
/// represent stays as estimated.
fn wakeup_instant(estimate: SystemTime, clock_seconds: Option<u64>) -> SystemTime {
    whole_wakeup_second(estimate, clock_seconds).unwrap_or(estimate)
}

fn whole_wakeup_second(estimate: SystemTime, clock_seconds: Option<u64>) -> Option<SystemTime> {
    let since_epoch = estimate.duration_since(UNIX_EPOCH).ok()?;
    let mut secs = since_epoch.as_secs();
    if since_epoch.subsec_nanos() > 0 {
        secs = secs.checked_add(1)?;
    }
    if let Some(clock) = clock_seconds {
        let nearest = (0..=CLOCK_SNAP_SECS)
            .flat_map(|offset| [secs.checked_add(offset), secs.checked_sub(offset)])
            .flatten()
            .find(|candidate| candidate % 60 == clock);
        if let Some(matched) = nearest {
            secs = matched;
        }
    }
    UNIX_EPOCH.checked_add(Duration::from_secs(secs))
}

/// Reads the seconds of the clock time in `scheduled for 21:36:00` from the result.
fn clock_seconds_from_result(text: &str) -> Option<u64> {
    const PREFIX: &str = "scheduled for ";
    let start = text.find(PREFIX)? + PREFIX.len();
    let clock = text.get(start..start + "HH:MM:SS".len())?;
    let mut parts = clock.split(':');
    let mut field = |max: u64| {
        parts
            .next()
            .filter(|part| part.len() == 2 && part.bytes().all(|b| b.is_ascii_digit()))
            .and_then(|part| part.parse::<u64>().ok())
            .filter(|value| *value <= max)
    };
    field(23)?;
    field(59)?;
    field(59)
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a non-negative delay in seconds; saturating float-to-int cast is intended"
)]
const fn f64_secs(value: f64) -> u64 {
    value as u64
}

/// Reads `(in 1244s)` from Claude Code's `ScheduleWakeup` result.
fn delay_from_result(text: &str) -> Option<u64> {
    let start = text.find("(in ")? + "(in ".len();
    let rest = text.get(start..)?;
    let digits_end = rest.find(|c: char| !c.is_ascii_digit())?;
    if !rest.get(digits_end..)?.starts_with("s)") {
        return None;
    }
    rest.get(..digits_end)?.parse().ok()
}

fn present_wakeup_call(tool: &mut ToolCallInfo, input: Option<&Value>) {
    let stop = input
        .and_then(|input| input.get("stop"))
        .and_then(Value::as_bool)
        == Some(true);
    tool.name = String::from(if stop {
        "Cancel wake-up"
    } else {
        "Schedule wake-up"
    });
    wakeup_reason(input).clone_into(&mut tool.summary);
    tool.output = None;
}

/// The `reason` the agent gave for its wake-up, trimmed; empty when it gave none.
fn wakeup_reason(input: Option<&Value>) -> &str {
    input
        .and_then(|input| input.get("reason"))
        .and_then(Value::as_str)
        .map_or_default(str::trim)
}

fn tool_name(update: &Value) -> Option<&str> {
    update.get("name").and_then(Value::as_str).or_else(|| {
        update
            .pointer("/_meta/claudeCode/toolName")
            .and_then(Value::as_str)
    })
}

/// Text of a tool result from `rawOutput` or text `content` blocks.
fn tool_result_text(update: &Value) -> String {
    let mut text = String::new();
    for_each_result_text(update, |piece| text.push_str(piece));
    text
}

/// Calls `visit` with each text piece of a tool result (`rawOutput` or text `content` blocks).
fn for_each_result_text(update: &Value, mut visit: impl FnMut(&str)) {
    let mut push = |value: &Value| {
        let piece = value
            .as_str()
            .or_else(|| value.get("text").and_then(Value::as_str))
            .or_else(|| value.pointer("/content/text").and_then(Value::as_str));
        if let Some(piece) = piece {
            visit(piece);
        }
    };
    for key in ["rawOutput", "raw_output", "content"] {
        match update.get(key) {
            Some(Value::Array(items)) => items.iter().for_each(&mut push),
            Some(value) => push(value),
            None => {}
        }
    }
}

fn string_field(value: &Value, key: &str) -> Option<String> {
    value
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
}

#[cfg(test)]
mod tests;
