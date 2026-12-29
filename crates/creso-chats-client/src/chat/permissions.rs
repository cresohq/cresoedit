//! Permission requests of a chat: the one shown and those waiting behind it.
//!
//! An agent can ask for several tools at once (parallel tool calls). The chat shows one prompt
//! at a time; the others wait in order, so none is left unanswered while its tool call stays
//! "Queued" in the agent.

use creso_agents::delegation::routed_child;
use creso_agents::{AgentRunState, PermissionRequest};

use super::ChatInfo;

impl ChatInfo {
    /// Shows `request`, or puts it behind the prompt already shown. A request the agent sends
    /// again under the same ID replaces the earlier copy.
    pub fn ask_permission(&mut self, request: PermissionRequest) {
        match self.pending_permission.as_mut() {
            Some(shown) if shown.request_id == request.request_id => *shown = request,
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
            }
            None => self.pending_permission = Some(request),
        }
        self.run_state = AgentRunState::WaitingForApproval;
    }

    /// Removes request `request_id` once it was answered and shows the next waiting one.
    /// Returns whether the request was known; [`Self::pending_permission`] is then the next
    /// prompt, or `None` when the chat waits for nothing more.
    pub fn settle_permission(&mut self, request_id: &str) -> bool {
        if self
            .pending_permission
            .as_ref()
            .is_some_and(|shown| shown.request_id == request_id)
        {
            self.pending_permission = self.queued_permissions.pop_front();
            return true;
        }
        let before = self.queued_permissions.len();
        self.queued_permissions
            .retain(|waiting| waiting.request_id != request_id);
        before != self.queued_permissions.len()
    }

    /// Whether the chat waits for an answer to `request_id`, shown or behind the shown one.
    #[must_use]
    pub fn awaits_permission(&self, request_id: &str) -> bool {
        let shown = self.pending_permission.iter();
        shown
            .chain(&self.queued_permissions)
            .any(|request| request.request_id == request_id)
    }

    /// The request id of the plan the chat waits for, if any.
    #[must_use]
    pub fn open_plan(&self) -> Option<&str> {
        self.pending_plan
            .as_ref()
            .map(|plan| plan.request_id.as_str())
    }

    /// The option that rejects the plan the permission request `request_id` asks to accept, if it
    /// is open and does. A subagent's plan does not count: the next message goes to its parent.
    #[must_use]
    pub fn plan_permission_rejection(&self, request_id: &str) -> Option<&str> {
        if routed_child(request_id).is_some() {
            return None;
        }
        let shown = self.pending_permission.iter();
        shown
            .chain(&self.queued_permissions)
            .find(|request| request.request_id == request_id)?
            .plan_rejection()
    }

    /// The open request about a plan that can be rejected with a reason.
    #[must_use]
    pub fn takes_rejection_reason(&self) -> Option<&str> {
        self.open_plan().or_else(|| {
            let request = self.pending_permission.as_ref()?.request_id.as_str();
            self.plan_permission_rejection(request).map(|_| request)
        })
    }

    /// Drops the shown and the waiting requests (the turn ended, or the chat starts over).
    pub fn clear_permissions(&mut self) {
        self.pending_permission = None;
        self.queued_permissions.clear();
    }

    /// Number of requests waiting behind the shown one.
    pub fn queued_permission_count(&self) -> usize {
        self.queued_permissions.len()
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use creso_agents::{AgentRunState, PermissionRequest, ProviderId};

    use super::ChatInfo;

    fn request(id: &str) -> PermissionRequest {
        PermissionRequest {
            request_id: id.into(),
            title: id.into(),
            detail: String::new(),
            tool_name: None,
            command: None,
            file_path: None,
            crosses_sandbox_boundary: false,
            mcp_server: None,
            options: Vec::new(),
        }
    }

    fn shown(session: &ChatInfo) -> Option<&str> {
        session
            .pending_permission
            .as_ref()
            .map(|request| request.request_id.as_str())
    }

    #[test]
    fn requests_wait_in_order_and_answers_show_the_next() {
        let mut session = ChatInfo::new(
            "chat".into(),
            PathBuf::from("/w"),
            ProviderId::Claude,
            "Chat".into(),
        );
        session.ask_permission(request("a"));
        session.ask_permission(request("b"));
        session.ask_permission(request("c"));
        session.ask_permission(request("b"));
        assert_eq!(shown(&session), Some("a"));
        assert_eq!(session.queued_permission_count(), 2);
        assert_eq!(session.run_state, AgentRunState::WaitingForApproval);

        assert!(!session.settle_permission("unknown"));
        assert!(session.settle_permission("c"));
        assert!(session.settle_permission("a"));
        assert_eq!(shown(&session), Some("b"));
        assert!(session.settle_permission("b"));
        assert_eq!(shown(&session), None);

        session.ask_permission(request("d"));
        session.ask_permission(request("e"));
        session.clear_permissions();
        assert_eq!(shown(&session), None);
        assert_eq!(session.queued_permission_count(), 0);
    }
}
