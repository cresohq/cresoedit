//! Permission and plan prompt formatting and safe user-decision parsing.
//!
//! By default, `cresocli` never silently approves any permission request.

use std::fmt::Write as _;

use creso_agents::{AgentPlan, PermissionOption, PermissionOptionKind, PermissionRequest};

use crate::sanitize::{escape_multiline, sanitize_line};

/// Last line of a permission prompt.
pub(crate) const PERMISSION_QUESTION: &str =
    "Choose option number or 'n' to deny (default: deny): ";
/// Last line of a plan prompt.
pub(crate) const PLAN_QUESTION: &str = "Accept plan? [y/N]: ";
/// Startup warning shown whenever `--dangerously-skip-permissions` is active.
pub(crate) const SKIP_PERMISSIONS_WARNING: &str = "WARNING: --dangerously-skip-permissions is active for this run. \
Unique allow-once permission requests will be auto-approved and logged; plans and unrecognized requests still require confirmation.";

/// Parsed user response to a [`PermissionRequest`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PermissionReply {
    /// Reply with the chosen protocol option ID.
    OptionId(String),
    /// Explicitly deny/cancel the request.
    Deny,
}

/// Formats a [`PermissionRequest`] for plain-text terminal display with all untrusted fields
/// sanitized against ANSI escape codes and control characters.
pub(crate) fn format_permission_prompt(request: &PermissionRequest, queued: usize) -> String {
    let mut out = String::new();
    let title = sanitize_line(&request.title);
    if queued > 0 {
        let _ = writeln!(
            out,
            "\n[permission required] {title} ({queued} more queued)"
        );
    } else {
        let _ = writeln!(out, "\n[permission required] {title}");
    }
    if let Some(tool) = request.tool_name.as_deref().filter(|s| !s.is_empty()) {
        let _ = writeln!(out, "  tool: {}", sanitize_line(tool));
    }
    if let Some(cmd) = request.command.as_deref().filter(|s| !s.is_empty()) {
        let _ = writeln!(out, "  command: {}", sanitize_line(cmd));
    }
    if let Some(path) = &request.file_path {
        let _ = writeln!(
            out,
            "  path: {}",
            sanitize_line(&path.display().to_string())
        );
    }
    if let Some(server) = request.mcp_server.as_deref().filter(|s| !s.is_empty()) {
        let _ = writeln!(out, "  mcp server: {}", sanitize_line(server));
    }
    if request.crosses_sandbox_boundary {
        let _ = writeln!(
            out,
            "  warning: requests access outside the sandbox boundary"
        );
    }
    if !request.detail.trim().is_empty() {
        out.push_str(
            "  detail:
",
        );
        push_quoted(request.detail.trim(), &mut out);
    }
    for (idx, option) in request.options.iter().enumerate() {
        let kind = option_kind_label(option.kind);
        let _ = writeln!(
            out,
            "  [{}] {} ({kind})",
            idx + 1,
            sanitize_line(&option.label)
        );
    }
    out.push_str(PERMISSION_QUESTION);
    out
}

/// Appends agent text with a bar before every line, so it cannot imitate a prompt of its own.
fn push_quoted(text: &str, out: &mut String) {
    for line in escape_multiline(text).lines() {
        let _ = writeln!(out, "  | {line}");
    }
}

/// Formats an [`AgentPlan`] including its overview, markdown body, and checklist for plain-text
/// approval review.
pub(crate) fn format_plan_prompt(plan: &AgentPlan, queued: usize) -> String {
    let mut out = String::new();
    let title = plan
        .name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map_or_else(|| String::from("Plan"), sanitize_line);
    if queued > 0 {
        let _ = writeln!(
            out,
            "\n[plan approval required] {title} ({queued} more queued)"
        );
    } else {
        let _ = writeln!(out, "\n[plan approval required] {title}");
    }
    if let Some(overview) = plan
        .overview
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        out.push_str("  overview:\n");
        push_quoted(overview, &mut out);
    }
    let body = plan.plan_markdown.trim();
    if !body.is_empty() {
        out.push_str("  plan:\n");
        push_quoted(body, &mut out);
    }
    if !plan.phases.is_empty() {
        let _ = writeln!(out);
        for phase in &plan.phases {
            let _ = writeln!(out, "Phase: {}", sanitize_line(&phase.name));
            for todo in &phase.todos {
                let _ = writeln!(
                    out,
                    "  - [{}] {}",
                    todo.status.display_name(),
                    sanitize_line(&todo.content)
                );
            }
        }
    } else if !plan.todos.is_empty() {
        let _ = writeln!(out);
        for todo in &plan.todos {
            let _ = writeln!(
                out,
                "- [{}] {}",
                todo.status.display_name(),
                sanitize_line(&todo.content)
            );
        }
    }
    out.push('\n');
    out.push_str(PLAN_QUESTION);
    out
}

/// Parses a user's line of input for a pending permission prompt.
///
/// Never silently approves: empty input and explicit deny words return [`PermissionReply::Deny`],
/// `"y"`/`"yes"` only match an `AllowOnce` option, and unrecognized input returns `None` so the
/// caller re-prompts instead of approving.
pub(crate) fn parse_permission_choice(
    input: &str,
    options: &[PermissionOption],
) -> Option<PermissionReply> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Some(PermissionReply::Deny);
    }

    let lower = trimmed.to_ascii_lowercase();
    if matches!(lower.as_str(), "n" | "no" | "d" | "deny" | "reject") {
        return Some(PermissionReply::Deny);
    }

    if let Ok(number) = trimmed.parse::<usize>()
        && let Some(index) = number.checked_sub(1)
        && let Some(option) = options.get(index)
    {
        return Some(PermissionReply::OptionId(option.option_id.clone()));
    }

    if let Some(option) = options.iter().find(|opt| opt.option_id == trimmed) {
        return Some(PermissionReply::OptionId(option.option_id.clone()));
    }

    if matches!(lower.as_str(), "y" | "yes") {
        let allow_once = options
            .iter()
            .filter(|opt| opt.kind == PermissionOptionKind::AllowOnce)
            .collect::<Vec<_>>();
        if let [only] = allow_once.as_slice() {
            return Some(PermissionReply::OptionId(only.option_id.clone()));
        }
    }

    None
}

/// Returns the option ID to send when denying a permission request.
///
/// Prefers the first `RejectOnce` option when supplied by the provider; otherwise returns an
/// empty string, which cancels/denies the request in `AgentHub::respond_permission`.
pub(crate) fn deny_option_id(options: &[PermissionOption]) -> String {
    options
        .iter()
        .find(|opt| opt.kind == PermissionOptionKind::RejectOnce)
        .map_or_default(|opt| opt.option_id.clone())
}

/// Resolves a [`PermissionReply`] into the wire `option_id` for `AgentHub::respond_permission`.
pub(crate) fn reply_option_id(reply: PermissionReply, options: &[PermissionOption]) -> String {
    match reply {
        PermissionReply::OptionId(id) => id,
        PermissionReply::Deny => deny_option_id(options),
    }
}

/// Returns the option ID to auto-approve under `--dangerously-skip-permissions`, or `None` when
/// the request must still be confirmed by the user.
///
/// Safety rules:
/// - Only auto-approves when there is a **unique** [`PermissionOptionKind::AllowOnce`] option.
/// - Never picks `AllowAlways`, never guesses when options are empty/ambiguous, and never
///   auto-approves requests with unrecognized option shapes.
pub(crate) fn auto_approve_option_id(request: &PermissionRequest) -> Option<String> {
    let allow_once = request
        .options
        .iter()
        .filter(|opt| opt.kind == PermissionOptionKind::AllowOnce)
        .collect::<Vec<_>>();
    match allow_once.as_slice() {
        [only] => Some(only.option_id.clone()),
        _ => None,
    }
}

/// Formats a sanitized single-line audit log entry for an auto-approved permission request.
pub(crate) fn format_auto_approved_log(request: &PermissionRequest) -> String {
    let mut detail = sanitize_line(&request.title);
    if let Some(cmd) = request.command.as_deref().filter(|s| !s.is_empty()) {
        let _ = write!(detail, " — cmd: {}", sanitize_line(cmd));
    } else if let Some(path) = &request.file_path {
        let _ = write!(
            detail,
            " — path: {}",
            sanitize_line(&path.display().to_string())
        );
    } else if let Some(tool) = request.tool_name.as_deref().filter(|s| !s.is_empty()) {
        let _ = write!(detail, " — tool: {}", sanitize_line(tool));
    }
    if request.crosses_sandbox_boundary {
        detail.push_str(" [crosses sandbox boundary]");
    }
    format!("[auto-approved] {detail}")
}

const fn option_kind_label(kind: PermissionOptionKind) -> &'static str {
    match kind {
        PermissionOptionKind::AllowOnce => "allow once",
        PermissionOptionKind::AllowAlways => "allow always",
        PermissionOptionKind::RejectOnce => "reject once",
        PermissionOptionKind::RejectAlways => "reject always",
    }
}

#[cfg(test)]
mod tests;
