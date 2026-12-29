//! Answering the agent without asking the user.

use std::collections::VecDeque;
use std::path::Path;

use creso_agents::{AgentProfilesConfig, ApprovalMode, PermissionOptionKind, PermissionRequest};
use serde::{Deserialize, Serialize};

use super::ChatInfo;

/// How many answers are kept to be shown.
const MOST_KEPT: usize = 16;

/// What was allowed without asking since the message that allows it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unasked {
    pub count: u64,
    /// The last ones, oldest first.
    pub last: VecDeque<String>,
}

impl Unasked {
    pub fn note(&mut self, what: &str) {
        self.count = self.count.saturating_add(1);
        self.last.push_back(what.to_owned());
        while self.last.len() > MOST_KEPT {
            self.last.pop_front();
        }
    }

    /// What was allowed since there were `known`, as far as it is kept.
    pub fn since(&self, known: u64) -> impl Iterator<Item = &str> {
        let new = usize::try_from(self.count.saturating_sub(known)).unwrap_or(usize::MAX);
        let kept = self.last.len();
        self.last
            .iter()
            .skip(kept.saturating_sub(new))
            .map(String::as_str)
    }
}

/// What `request` is about, on one line.
#[must_use]
pub fn asked_for(request: &PermissionRequest) -> String {
    let filled = |text: &Option<String>| text.clone().filter(|text| !text.is_empty());
    let path = request.file_path.as_ref();
    let detail = filled(&request.command)
        .map(|command| format!(" — cmd: {command}"))
        .or_else(|| path.map(|path| format!(" — path: {}", path.display())))
        .or_else(|| filled(&request.tool_name).map(|tool| format!(" — tool: {tool}")));
    let warning = if request.crosses_sandbox_boundary {
        " [crosses sandbox boundary]"
    } else {
        ""
    };
    format!("{}{}{warning}", request.title, detail.unwrap_or_default())
}

/// The answer that allows `request` this one time, when there is exactly one.
#[must_use]
pub fn allows_once(request: &PermissionRequest) -> Option<&str> {
    // Claude and Qwen can ask about a plan through a permission prompt.
    if request.is_plan_approval() || request.plan_rejection().is_some() {
        return None;
    }
    let mut once = request
        .options
        .iter()
        .filter(|option| option.kind == PermissionOptionKind::AllowOnce);
    let only = once.next()?;
    once.next().is_none().then_some(only.option_id.as_str())
}

impl ChatInfo {
    /// How the chat answers what its agent asks: like its `project`, or in its own way.
    #[must_use]
    pub fn approval_mode(&self, project: &Path, profiles: &AgentProfilesConfig) -> ApprovalMode {
        if self.full_auto {
            return ApprovalMode::AutoApprove;
        }
        self.approval
            .unwrap_or_else(|| profiles.approval_mode_for_workspace(project))
    }
}
