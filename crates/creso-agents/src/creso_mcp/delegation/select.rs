//! Which allowed target runs a delegated task.
//!
//! Only the user's allowed targets are ever considered. Among them, a role-based choice skips
//! targets that cannot run now (a known usage limit or readiness problem) and, for read-only
//! roles, prefers another provider than the delegating chat's, so a review is a real second
//! opinion. An explicit target id is never swapped for another target.

use creso_core::agent_delegation::AgentDelegationSettings;

use super::{DelegateRequest, ResolvedTarget};
use crate::ProviderId;

/// What CresoEdit knows about the targets apart from their configuration.
pub struct SelectionContext<'a> {
    /// Provider of the delegating chat.
    pub chat_provider: Option<ProviderId>,
    /// Current settings (which roles are read-only).
    pub settings: &'a AgentDelegationSettings,
    /// Why a target cannot run now (usage limit, known readiness problem), if anything.
    pub problem: &'a dyn Fn(&ResolvedTarget) -> Option<String>,
    /// Target ids this task already ran on (a retry skips them).
    pub tried: &'a [String],
}

impl std::fmt::Debug for SelectionContext<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SelectionContext")
            .field("chat_provider", &self.chat_provider)
            .field("tried", &self.tried)
            .finish_non_exhaustive()
    }
}

/// The chosen target, with a note for the delegating agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Selection<'a> {
    /// The target that runs the task.
    pub target: &'a ResolvedTarget,
    /// For example that a read-only role had to use the chat's own provider.
    pub note: Option<String>,
}

/// Why no target was chosen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SelectError {
    /// The request does not match the allowed targets (unknown id, role nobody has).
    Rejected(String),
    /// Matching targets exist, but none can run the task now: the agent does it itself.
    Skipped(String),
}

/// Picks the target that runs `request`.
///
/// # Errors
///
/// [`SelectError::Rejected`] when nothing allowed matches the request, and
/// [`SelectError::Skipped`] when matching targets exist but none is ready.
pub fn select_target<'a>(
    targets: &'a [ResolvedTarget],
    request: &DelegateRequest,
    context: &SelectionContext<'_>,
) -> Result<Selection<'a>, SelectError> {
    if targets.is_empty() {
        return Err(SelectError::Rejected(String::from(
            "No delegation targets are available. The user allows them in Settings → Delegation.",
        )));
    }
    let known = || {
        targets
            .iter()
            .map(|target| target.id.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    };
    let available = || {
        targets.iter().filter(|target| {
            (!request.read_only || target.provider.supports_read_only())
                && !context.tried.contains(&target.id)
        })
    };
    if let Some(id) = request.target.as_deref() {
        let target = available()
            .find(|target| {
                target.id == id
                    && request
                        .role
                        .as_ref()
                        .is_none_or(|role| target.roles.contains(role))
            })
            .ok_or_else(|| {
                SelectError::Rejected(format!(
                    "Unknown or unsupported target for this task `{id}`. Allowed: {}.",
                    known()
                ))
            })?;
        return named(target, request, context);
    }
    let role = request.role.as_deref();
    let matching: Vec<&ResolvedTarget> = available()
        .filter(|target| role.is_none_or(|role| target.roles.iter().any(|known| known == role)))
        .collect();
    if matching.is_empty() {
        return Err(SelectError::Rejected(role.map_or_else(
            || String::from(
                "No delegation targets support this task. Check read_only in list_delegation_targets.",
            ),
            |role| format!("No allowed target has the role `{role}`. Allowed: {}.", known()),
        )));
    }
    let mut blocked = Vec::new();
    let mut ready = Vec::new();
    for target in matching {
        match (context.problem)(target) {
            Some(problem) => blocked.push((target, problem)),
            None => ready.push(target),
        }
    }
    let what = request
        .role
        .as_deref()
        .map_or_else(|| String::from("this task"), |role| format!("`{role}`"));
    let Some(&first) = ready.first() else {
        return Err(SelectError::Skipped(skip_message(
            &what,
            &blocked,
            request.role.as_deref(),
        )));
    };
    let read_only_role = request
        .role
        .as_deref()
        .is_some_and(|role| context.settings.role(role).read_only);
    let Some(chat) = context.chat_provider.filter(|_| read_only_role) else {
        return Ok(Selection {
            target: first,
            note: None,
        });
    };
    if let Some(&other) = ready.iter().find(|target| target.provider != chat) {
        return Ok(Selection {
            target: other,
            note: None,
        });
    }
    Ok(Selection {
        target: first,
        note: Some(format!(
            "No agent from another provider was ready for {what}, so this run came from the same provider as this chat ({}).",
            chat.display_name()
        )),
    })
}

/// The explicitly named `target`, refused while it cannot run now.
fn named<'a>(
    target: &'a ResolvedTarget,
    request: &DelegateRequest,
    context: &SelectionContext<'_>,
) -> Result<Selection<'a>, SelectError> {
    (context.problem)(target).map_or(Ok(Selection { target, note: None }), |problem| {
        Err(SelectError::Skipped(skip_message(
            &format!("`{}`", target.id),
            &[(target, problem)],
            request.role.as_deref(),
        )))
    })
}

/// The result text when nothing can run a task: names each reason and tells the agent to do the
/// task itself.
#[must_use]
pub fn skip_message(
    what: &str,
    blocked: &[(&ResolvedTarget, String)],
    role: Option<&str>,
) -> String {
    let reasons = blocked
        .iter()
        .map(|(target, problem)| format!("{} ({problem})", target.label()))
        .collect::<Vec<_>>()
        .join("; ");
    let mut text = format!("No agent ready for {what}");
    if !reasons.is_empty() {
        text.push_str(": ");
        text.push_str(&reasons);
    }
    text.push_str(
        ". Do the task yourself now (with your own subagent if you want); do not wait for a reset.",
    );
    text.push_str(if role == Some("review") {
        " Tell the user that the cross-provider review was skipped."
    } else {
        " Tell the user that the delegated task was skipped."
    });
    text
}

#[cfg(test)]
mod tests;
