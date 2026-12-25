//! Pure event rendering and state tracking for a `creso` chat session.

use std::collections::VecDeque;
use std::io::{self, Write};

use creso_agents::{AgentEvent, PermissionRequest, ToolCallStatus};

use crate::permissions::{format_permission_prompt, format_plan_prompt};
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
    /// Currently displayed permission prompt awaiting an explicit user decision.
    pub(crate) pending_permission: Option<PermissionRequest>,
    /// Additional permission prompts waiting behind [`Self::pending_permission`] in FIFO order.
    queued_permissions: VecDeque<PermissionRequest>,
    /// Pending plan approval request ID awaiting accept/reject.
    pub(crate) pending_plan_id: Option<String>,
    /// Whether the underlying agent subprocess exited.
    pub(crate) exited: bool,
    /// First fatal start/exit error reason so `creso` exits non-zero.
    pub(crate) failure: Option<String>,
}

impl CliSessionState {
    /// Displays `request` immediately if no prompt is shown, or appends it to the FIFO queue.
    ///
    /// A duplicate `request_id` updates the existing entry in place (mirroring desktop behavior).
    /// Returns `true` when the caller should print the shown prompt now.
    pub(crate) fn enqueue_permission(&mut self, request: PermissionRequest) -> bool {
        match self.pending_permission.as_mut() {
            Some(shown) if shown.request_id == request.request_id => {
                *shown = request;
                true
            }
            Some(_) => {
                if let Some(waiting) = self
                    .queued_permissions
                    .iter_mut()
                    .find(|waiting| waiting.request_id == request.request_id)
                {
                    *waiting = request;
                } else {
                    self.queued_permissions.push_back(request);
                }
                false
            }
            None => {
                self.pending_permission = Some(request);
                true
            }
        }
    }

    /// Removes the currently displayed permission request and promotes the next queued one.
    pub(crate) fn pop_permission(&mut self) -> Option<PermissionRequest> {
        let current = self.pending_permission.take()?;
        self.pending_permission = self.queued_permissions.pop_front();
        Some(current)
    }

    /// Number of permission requests waiting behind the currently displayed prompt.
    pub(crate) fn queued_permission_count(&self) -> usize {
        self.queued_permissions.len()
    }

    /// Clears the displayed prompt, all queued prompts, and any pending plan approval.
    ///
    /// Returns `(dropped_permission_count, dropped_plan)`.
    pub(crate) fn clear_pending_prompts(&mut self) -> (usize, bool) {
        let dropped_perms =
            usize::from(self.pending_permission.take().is_some()) + self.queued_permissions.len();
        self.queued_permissions.clear();
        let dropped_plan = self.pending_plan_id.take().is_some();
        (dropped_perms, dropped_plan)
    }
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
            print_tool_update(
                state,
                tool_call.status,
                &tool_call.summary,
                &tool_call.name,
                out,
            )?;
        }
        AgentEvent::PermissionRequested { request, .. } => {
            finish_stream(state, out)?;
            if state.enqueue_permission(request.clone()) {
                let queued = state.queued_permission_count();
                write!(out, "{}", format_permission_prompt(request, queued))?;
            } else {
                let waiting = state.queued_permission_count();
                writeln!(
                    out,
                    "[permission queued] ({waiting} waiting — answer the current prompt first)"
                )?;
            }
            out.flush()?;
        }
        AgentEvent::PlanRequested { plan, .. } => {
            finish_stream(state, out)?;
            state.pending_plan_id = Some(plan.request_id.clone());
            write!(out, "{}", format_plan_prompt(plan))?;
            out.flush()?;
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

fn print_tool_update(
    state: &mut CliSessionState,
    status: ToolCallStatus,
    summary: &str,
    name: &str,
    out: &mut dyn Write,
) -> io::Result<()> {
    let raw_label = if summary.trim().is_empty() {
        name.trim()
    } else {
        summary.trim()
    };
    let clean = sanitize_line(raw_label);
    if clean.is_empty() {
        return Ok(());
    }
    finish_stream(state, out)?;
    writeln!(out, "[tool:{}] {clean}", tool_status_label(status))?;
    out.flush()
}

fn report_cleared_prompts(state: &mut CliSessionState, out: &mut dyn Write) -> io::Result<()> {
    let (dropped_perms, dropped_plan) = state.clear_pending_prompts();
    if dropped_perms > 0 || dropped_plan {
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
