//! Pure event rendering and state tracking for a `creso` chat session.

use std::collections::HashMap;
use std::io::{self, Write};

use creso_agents::{AgentEvent, ToolCallInfo, ToolCallStatus};

use crate::prompts::{PendingPrompt, PromptQueue};
use crate::sanitize::{sanitize_line, sanitize_multiline};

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
pub(crate) struct CliSessionState {
    /// Whether the provider finished its initial handshake.
    pub(crate) connected: bool,
    /// Whether a turn is currently running.
    pub(crate) turn_active: bool,
    /// Active streaming line kind.
    pub(crate) stream: StreamKind,
    /// Permissions and plans awaiting an explicit user decision.
    pub(crate) prompts: PromptQueue,
    /// Label and last printed status of each unfinished tool call, by call ID.
    tools: HashMap<String, (String, ToolCallStatus)>,
    /// Whether the underlying agent subprocess exited.
    pub(crate) exited: bool,
    /// First fatal start/exit error reason so `creso` exits non-zero.
    pub(crate) failure: Option<String>,
}

/// Applies a single [`AgentEvent`] to `state` and writes sanitized plain-text output to `out`.
pub(crate) fn handle_event(
    state: &mut CliSessionState,
    event: &AgentEvent,
    out: &mut dyn Write,
) -> io::Result<()> {
    match event {
        AgentEvent::Connected {
            remote_session_id,
            account_label,
            ..
        } => {
            state.connected = true;
            print_connected(remote_session_id, account_label.as_deref(), out)?;
        }
        AgentEvent::TextDelta { delta, .. } => print_text_delta(state, delta, out)?,
        AgentEvent::ThinkingDelta { delta, .. } => print_thinking_delta(state, delta, out)?,
        AgentEvent::ToolCallUpdated { tool_call, .. } => {
            print_tool_update(state, tool_call, out)?;
        }
        AgentEvent::PermissionRequested { request, .. } => {
            show_prompt(state, PendingPrompt::Permission(request.clone()), out)?;
        }
        AgentEvent::PlanRequested { plan, .. } => {
            show_prompt(state, PendingPrompt::Plan(plan.clone()), out)?;
        }
        AgentEvent::TurnCompleted { stop_reason, .. } => {
            finish_stream(state, out)?;
            state.turn_active = false;
            report_cleared_prompts(state, out)?;
            if let Some(reason) = stop_reason.as_deref()
                && reason != "end_turn"
            {
                writeln!(out, "[turn ended: {}]", sanitize_line(reason))?;
            }
            out.flush()?;
        }
        AgentEvent::Error { message, .. } => {
            finish_stream(state, out)?;
            state.turn_active = false;
            let clean = sanitize_multiline(message);
            if !state.connected && state.failure.is_none() {
                state.failure = Some(sanitize_line(message));
            }
            report_cleared_prompts(state, out)?;
            writeln!(out, "[error] {clean}")?;
            out.flush()?;
        }
        AgentEvent::Exited { exit_code, .. } => {
            finish_stream(state, out)?;
            state.turn_active = false;
            state.exited = true;
            match exit_code {
                Some(code) if *code != 0 && state.failure.is_none() => {
                    state.failure = Some(format!("agent exited with code {code}"));
                }
                None if !state.connected && state.failure.is_none() => {
                    state.failure = Some(String::from("agent failed to start"));
                }
                _ => {}
            }
            report_cleared_prompts(state, out)?;
            match exit_code {
                Some(code) => writeln!(out, "[exited] code={code}")?,
                None => writeln!(out, "[exited]")?,
            }
            out.flush()?;
        }
        AgentEvent::SteerFinished { .. }
        | AgentEvent::TitleUpdated { .. }
        | AgentEvent::TodosUpdated { .. }
        | AgentEvent::AcpPlanUpdated { .. }
        | AgentEvent::ConfigOptionsUpdated { .. }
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

fn show_prompt(
    state: &mut CliSessionState,
    prompt: PendingPrompt,
    out: &mut dyn Write,
) -> io::Result<()> {
    finish_stream(state, out)?;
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

fn report_cleared_prompts(state: &mut CliSessionState, out: &mut dyn Write) -> io::Result<()> {
    if state.prompts.clear() {
        writeln!(out, "[pending prompt closed — turn ended]")?;
    }
    Ok(())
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
