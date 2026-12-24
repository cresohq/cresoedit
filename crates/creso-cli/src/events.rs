//! Pure event rendering and state tracking for a `creso` chat session.

use std::io::{self, Write};

use creso_agents::{AgentEvent, PermissionRequest, ToolCallStatus};

use crate::permissions::format_permission_prompt;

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
    /// Pending permission prompt awaiting an explicit user decision.
    pub(crate) pending_permission: Option<PermissionRequest>,
    /// Pending plan approval request ID awaiting accept/reject.
    pub(crate) pending_plan_id: Option<String>,
    /// Whether the underlying agent subprocess exited.
    pub(crate) exited: bool,
}

/// Applies a single [`AgentEvent`] to `state` and writes plain-text output to `out`.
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
        AgentEvent::TextDelta { delta, .. } => {
            if state.stream == StreamKind::Thinking {
                finish_stream(state, out)?;
            }
            state.stream = StreamKind::Text;
            write!(out, "{delta}")?;
            out.flush()?;
        }
        AgentEvent::ThinkingDelta { delta, .. } => {
            if state.stream == StreamKind::Text {
                finish_stream(state, out)?;
            }
            if state.stream != StreamKind::Thinking {
                write!(out, "[thinking] ")?;
                state.stream = StreamKind::Thinking;
            }
            write!(out, "{delta}")?;
            out.flush()?;
        }
        AgentEvent::ToolCallUpdated { tool_call, .. } => {
            finish_stream(state, out)?;
            let status = tool_status_label(tool_call.status);
            let label = if tool_call.summary.is_empty() {
                &tool_call.name
            } else {
                &tool_call.summary
            };
            writeln!(out, "[tool:{status}] {label}")?;
            out.flush()?;
        }
        AgentEvent::PermissionRequested { request, .. } => {
            finish_stream(state, out)?;
            state.pending_permission = Some(request.clone());
            write!(out, "{}", format_permission_prompt(request))?;
            out.flush()?;
        }
        AgentEvent::PlanRequested { plan, .. } => {
            finish_stream(state, out)?;
            state.pending_plan_id = Some(plan.request_id.clone());
            writeln!(
                out,
                "\n[plan approval required] {}",
                plan.name.as_deref().unwrap_or("Plan")
            )?;
            write!(out, "Accept plan? [y/N]: ")?;
            out.flush()?;
        }
        AgentEvent::TurnCompleted { stop_reason, .. } => {
            finish_stream(state, out)?;
            state.turn_active = false;
            if let Some(reason) = stop_reason.as_deref()
                && reason != "end_turn"
            {
                writeln!(out, "[turn ended: {reason}]")?;
                out.flush()?;
            }
        }
        AgentEvent::Error { message, .. } => {
            finish_stream(state, out)?;
            state.turn_active = false;
            writeln!(out, "[error] {message}")?;
            out.flush()?;
        }
        AgentEvent::Exited { exit_code, .. } => {
            finish_stream(state, out)?;
            state.turn_active = false;
            state.exited = true;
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
    write!(out, "[connected] session={remote_session_id}")?;
    if let Some(label) = account_label.filter(|s| !s.is_empty()) {
        write!(out, " account={label}")?;
    }
    writeln!(out)?;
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
