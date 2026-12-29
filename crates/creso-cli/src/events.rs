//! Pure event rendering and state tracking for a `cresocli` chat session.

use std::collections::HashMap;
use std::io::{self, Write};
use std::path::PathBuf;

use creso_agents::{AgentEvent, ConfigOption, ToolCallInfo, ToolCallStatus};

use crate::chat_settings::{ChatSettings, Outcome, SettingChange};
use crate::commands::is_normal_end;
use crate::permissions::{auto_approve_option_id, format_auto_approved_log};
use crate::prompts::{PendingPrompt, PromptQueue};
use crate::sanitize::{sanitize_line, sanitize_multiline};
use crate::wording::for_terminal;

const PROMPT_CLOSED: &str = "[pending prompt closed — turn ended]";

/// Which delta stream is currently mid-line on stdout.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StreamKind {
    /// No active partial line.
    #[default]
    Idle,
    /// Assistant text delta stream.
    Text,
    /// Assistant thinking delta stream.
    Thinking,
}

/// Minimal session state tracked while streaming agent events to plain text.
#[derive(Debug, Default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "session flags are independent lifecycle bits, not a packed mode enum"
)]
pub(crate) struct CliSessionState {
    /// Whether the provider finished its initial handshake.
    pub(crate) connected: bool,
    /// Whether a turn is currently running.
    pub(crate) turn_active: bool,
    /// Active streaming line kind.
    pub(crate) stream: StreamKind,
    /// Permissions and plans awaiting an explicit user decision.
    pub(crate) prompts: PromptQueue,
    /// Agent output that arrived while a prompt was open, printed after the answer.
    held: Vec<u8>,
    /// An accepted plan still has to be started once no turn is running.
    pub(crate) plan_accepted: bool,
    /// The session has a mode option that can leave plan mode (`agent`).
    pub(crate) has_agent_mode: bool,
    /// Label and last printed status of each unfinished tool call, by call ID.
    tools: HashMap<String, (String, ToolCallStatus)>,
    /// Whether the underlying agent subprocess exited.
    pub(crate) exited: bool,
    /// First fatal start/exit error reason so `cresocli` exits non-zero.
    pub(crate) failure: Option<String>,
    /// Explicit opt-in flag from `--dangerously-skip-permissions`.
    pub(crate) skip_permissions: bool,
    /// Pending `(request_id, option_id)` auto-approvals to send back to the agent hub.
    pub(crate) auto_approvals: Vec<(String, String)>,
    /// Mode, model, and effort of the chat.
    pub(crate) settings: ChatSettings,
    /// Changes of the settings to send to the agent.
    pub(crate) changes: Vec<SettingChange>,
    /// Messages that wait until the settings chosen before the connection apply.
    pub(crate) waiting: Vec<String>,
    /// Folder of the chat, which the rules of Auto depend on.
    pub(crate) cwd: PathBuf,
}

/// Applies a single [`AgentEvent`] to `state` and writes sanitized plain-text output to `out`.
pub(crate) fn handle_event(
    state: &mut CliSessionState,
    event: &AgentEvent,
    out: &mut dyn Write,
) -> io::Result<()> {
    if state.prompts.front().is_some()
        && matches!(
            event,
            AgentEvent::TextDelta { .. }
                | AgentEvent::ThinkingDelta { .. }
                | AgentEvent::ToolCallUpdated { .. }
        )
    {
        // Nothing may scroll the open question away or imitate another one below it.
        let mut held = std::mem::take(&mut state.held);
        let result = print_output(state, event, &mut held);
        state.held = held;
        return result;
    }
    match event {
        AgentEvent::Connected {
            remote_session_id,
            account_label,
            models,
            config_options,
            ..
        } => {
            state.connected = true;
            state.has_agent_mode = has_agent_mode(config_options);
            print_connected(remote_session_id, account_label.as_deref(), out)?;
            let outcome = state.settings.connect(models, config_options);
            apply_settings(state, outcome, out)?;
        }
        AgentEvent::TextDelta { .. }
        | AgentEvent::ThinkingDelta { .. }
        | AgentEvent::ToolCallUpdated { .. } => print_output(state, event, out)?,
        AgentEvent::PermissionRequested { request, .. } => {
            handle_permission_requested(state, request, out)?;
        }
        AgentEvent::PlanRequested { plan, .. } => {
            show_prompt(state, PendingPrompt::Plan(plan.clone()), out)?;
        }
        AgentEvent::TurnCompleted { stop_reason, .. } => {
            release_held(state, out)?;
            finish_stream(state, out)?;
            state.turn_active = false;
            if state.prompts.clear_permissions() {
                writeln!(out, "{PROMPT_CLOSED}")?;
            }
            if let Some(reason) = stop_reason.as_deref()
                && !is_normal_end(reason)
            {
                writeln!(out, "[turn ended: {}]", sanitize_line(reason))?;
            }
            show_front(state, out)?;
        }
        AgentEvent::Error { message, .. } => {
            release_held(state, out)?;
            finish_stream(state, out)?;
            let is_setting = state.settings.note_error(message);
            let message = for_terminal(message);
            // A setting that did not change is no reason to stop.
            if !is_setting && !state.connected && state.failure.is_none() {
                state.failure = Some(sanitize_line(&message));
            }
            writeln!(out, "[error] {}", sanitize_multiline(&message))?;
            // The error may be recoverable, so open prompts still wait for their answer.
            show_front(state, out)?;
        }
        AgentEvent::Exited { exit_code, .. } => print_exited(state, *exit_code, out)?,
        AgentEvent::ConfigOptionsUpdated { options, .. } => {
            state.has_agent_mode = has_agent_mode(options);
            let outcome = state.settings.observe(options);
            apply_settings(state, outcome, out)?;
        }
        AgentEvent::SteerFinished { .. }
        | AgentEvent::TitleUpdated { .. }
        | AgentEvent::TodosUpdated { .. }
        | AgentEvent::AcpPlanUpdated { .. }
        | AgentEvent::CommandsUpdated { .. }
        | AgentEvent::UsageUpdated { .. }
        | AgentEvent::AccountUpdated { .. }
        | AgentEvent::CodexCheckpointRecorded { .. }
        | AgentEvent::AutonomousTurnStarted { .. }
        | AgentEvent::BackgroundTaskUpdated { .. }
        | AgentEvent::WakeupChanged { .. } => {}
    }
    Ok(())
}

fn print_exited(
    state: &mut CliSessionState,
    exit_code: Option<i32>,
    out: &mut dyn Write,
) -> io::Result<()> {
    release_held(state, out)?;
    finish_stream(state, out)?;
    state.turn_active = false;
    state.exited = true;
    match exit_code {
        Some(code) if code != 0 && state.failure.is_none() => {
            state.failure = Some(format!("agent exited with code {code}"));
        }
        None if state.failure.is_none() => {
            state.failure = Some(String::from(if state.connected {
                "agent stopped unexpectedly"
            } else {
                "agent failed to start"
            }));
        }
        _ => {}
    }
    if state.prompts.clear() {
        writeln!(out, "{PROMPT_CLOSED}")?;
    }
    match exit_code {
        Some(code) => writeln!(out, "[exited] code={code}")?,
        None => writeln!(out, "[exited]")?,
    }
    out.flush()
}

/// Tells what the agent changed on its own and keeps what it has to be told.
fn apply_settings(
    state: &mut CliSessionState,
    outcome: Outcome,
    out: &mut dyn Write,
) -> io::Result<()> {
    state.changes.extend(outcome.changes);
    if outcome.notices.is_empty() {
        return Ok(());
    }
    release_held(state, out)?;
    finish_stream(state, out)?;
    for notice in outcome.notices {
        writeln!(out, "[notice] {notice}")?;
    }
    show_front(state, out)
}

/// Whether the session has a mode that carries plans out.
pub(crate) fn has_agent_mode(options: &[ConfigOption]) -> bool {
    options.iter().any(|option| {
        option.id == "mode" && option.choices.iter().any(|choice| choice.value == "agent")
    })
}

fn print_output(
    state: &mut CliSessionState,
    event: &AgentEvent,
    out: &mut dyn Write,
) -> io::Result<()> {
    match event {
        AgentEvent::TextDelta { delta, .. } => print_text_delta(state, delta, out)?,
        AgentEvent::ThinkingDelta { delta, .. } => print_thinking_delta(state, delta, out)?,
        AgentEvent::ToolCallUpdated { tool_call, .. } => {
            print_tool_update(state, tool_call, out)?;
        }
        _ => {}
    }
    Ok(())
}

fn print_connected(
    remote_session_id: &str,
    account_label: Option<&str>,
    out: &mut dyn Write,
) -> io::Result<()> {
    write!(
        out,
        "[connected] session={}",
        sanitize_line(remote_session_id)
    )?;
    if let Some(label) = account_label.filter(|s| !s.is_empty()) {
        write!(out, " account={}", sanitize_line(label))?;
    }
    writeln!(out)?;
    out.flush()
}

fn print_text_delta(
    state: &mut CliSessionState,
    delta: &str,
    out: &mut dyn Write,
) -> io::Result<()> {
    if state.stream == StreamKind::Thinking {
        finish_stream(state, out)?;
    }
    let clean = sanitize_multiline(delta);
    if clean.is_empty() {
        return Ok(());
    }
    state.stream = StreamKind::Text;
    write!(out, "{clean}")?;
    out.flush()
}

fn print_thinking_delta(
    state: &mut CliSessionState,
    delta: &str,
    out: &mut dyn Write,
) -> io::Result<()> {
    if state.stream == StreamKind::Text {
        finish_stream(state, out)?;
    }
    let clean = sanitize_multiline(delta);
    if clean.is_empty() {
        return Ok(());
    }
    if state.stream != StreamKind::Thinking {
        write!(out, "[thinking] ")?;
        state.stream = StreamKind::Thinking;
    }
    write!(out, "{clean}")?;
    out.flush()
}

fn handle_permission_requested(
    state: &mut CliSessionState,
    request: &creso_agents::PermissionRequest,
    out: &mut dyn Write,
) -> io::Result<()> {
    if state.skip_permissions
        // Plans always ask.
        && !request.is_plan_approval()
        && let Some(option_id) = auto_approve_option_id(request)
    {
        let log = format_auto_approved_log(request);
        finish_stream(state, out)?;
        writeln!(out, "{log}")?;
        out.flush()?;
        state
            .auto_approvals
            .push((request.request_id.clone(), option_id));
        return Ok(());
    }
    if let Some(option_id) = state.settings.auto_answer(request, &state.cwd, false) {
        state
            .auto_approvals
            .push((request.request_id.clone(), option_id));
        return Ok(());
    }
    show_prompt(state, PendingPrompt::Permission(request.clone()), out)
}

fn show_prompt(
    state: &mut CliSessionState,
    prompt: PendingPrompt,
    out: &mut dyn Write,
) -> io::Result<()> {
    if state.prompts.front().is_none() {
        finish_stream(state, out)?;
    }
    write!(out, "{}", state.prompts.enqueue(prompt))?;
    out.flush()
}

/// Prints a tool call when its label or status changed.
///
/// Later updates often carry only the call ID and a status, so the label is remembered per call.
fn print_tool_update(
    state: &mut CliSessionState,
    tool_call: &ToolCallInfo,
    out: &mut dyn Write,
) -> io::Result<()> {
    let status = tool_call.status;
    let known = state.tools.get(&tool_call.call_id);
    let label = [tool_call.summary.trim(), tool_call.name.trim()]
        .into_iter()
        .find(|label| !label.is_empty())
        .map(sanitize_line)
        .or_else(|| known.map(|(label, _)| label.clone()));
    let Some(label) = label else {
        return Ok(());
    };
    let unchanged = known.is_some_and(|(old, printed)| *old == label && *printed == status);
    if matches!(status, ToolCallStatus::Completed | ToolCallStatus::Failed) {
        state.tools.remove(&tool_call.call_id);
    } else if !tool_call.call_id.is_empty() {
        state
            .tools
            .insert(tool_call.call_id.clone(), (label.clone(), status));
    }
    if unchanged {
        return Ok(());
    }
    finish_stream(state, out)?;
    writeln!(out, "[tool:{}] {label}", tool_status_label(status))?;
    out.flush()
}

/// Prints the output held back while a prompt was open.
fn release_held(state: &mut CliSessionState, out: &mut dyn Write) -> io::Result<()> {
    out.write_all(&std::mem::take(&mut state.held))
}

/// Prints what an open prompt still held back when the chat ends.
pub(crate) fn flush_held(state: &mut CliSessionState, out: &mut dyn Write) -> io::Result<()> {
    if state.held.is_empty() {
        return Ok(());
    }
    writeln!(out)?;
    release_held(state, out)?;
    finish_stream(state, out)?;
    out.flush()
}

/// Prints the held output and then the next open prompt, if there is one.
pub(crate) fn show_front(state: &mut CliSessionState, out: &mut dyn Write) -> io::Result<()> {
    release_held(state, out)?;
    if let Some(prompt) = state.prompts.render_front() {
        finish_stream(state, out)?;
        write!(out, "{prompt}")?;
    }
    out.flush()
}

fn finish_stream(state: &mut CliSessionState, out: &mut dyn Write) -> io::Result<()> {
    if state.stream != StreamKind::Idle {
        writeln!(out)?;
        state.stream = StreamKind::Idle;
    }
    Ok(())
}

const fn tool_status_label(status: ToolCallStatus) -> &'static str {
    match status {
        ToolCallStatus::Pending => "pending",
        ToolCallStatus::Running => "running",
        ToolCallStatus::Completed => "done",
        ToolCallStatus::Failed => "failed",
    }
}

#[cfg(test)]
mod tests;
