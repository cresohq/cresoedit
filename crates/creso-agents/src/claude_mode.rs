//! Claude Code's permission mode, driven by CresoEdit's approval mode.
//!
//! Claude Code reports its own permission mode as the ACP config option `mode` (Manual, Accept
//! edits, Plan, Auto, Bypass permissions). CresoEdit hides that dropdown and keeps its approval
//! mode as the only permission control: [`ApprovalMode::Ask`] runs Claude in `default`,
//! [`ApprovalMode::Auto`] in `auto`, and [`ApprovalMode::AutoApprove`] in `bypassPermissions`.
//! Plan mode stays a separate choice.

use crate::{ApprovalMode, ConfigOption, ConfigOptionChoice, ProviderId};

/// ACP config option ID of Claude Code's permission mode.
pub const MODE_OPTION_ID: &str = "mode";
/// Start of the error that tells that Claude Code did not take a mode.
pub(crate) const MODE_ERROR: &str = "Could not switch Claude Code to its";
/// Start of the error that tells that Claude Code keeps another mode than the one it should have.
pub(crate) const MODE_STUCK: &str = "Claude Code stays in its";
/// Claude Code's plan mode value.
pub const PLAN_MODE: &str = "plan";
/// Claude Code's mode that asks before every change.
const DEFAULT_MODE: &str = "default";
/// Claude Code's mode where its own classifier decides.
const AUTO_MODE: &str = "auto";
/// Claude Code's mode that accepts every permission.
const BYPASS_MODE: &str = "bypassPermissions";

/// ID of the single permission control the Remote Companion shows for Claude chats.
pub const PERMISSION_OPTION_ID: &str = "creso_permission";
const ASK_VALUE: &str = "ask";
const AUTO_VALUE: &str = "auto";
const FULL_AUTO_VALUE: &str = "full_auto";

/// Whether `option` is Claude Code's own permission mode, which CresoEdit's approval mode replaces.
pub fn is_claude_mode_option(provider: ProviderId, option: &ConfigOption) -> bool {
    provider == ProviderId::Claude && option.id == MODE_OPTION_ID
}

/// Claude Code's permission mode option among `options`.
pub fn claude_mode_option(options: &[ConfigOption]) -> Option<&ConfigOption> {
    options.iter().find(|opt| opt.id == MODE_OPTION_ID)
}

/// Whether Claude Code is in plan mode.
pub fn is_plan_active(option: &ConfigOption) -> bool {
    option.current_value == PLAN_MODE
}

/// Whether Claude Code offers plan mode.
pub fn offers_plan(option: &ConfigOption) -> bool {
    option
        .choices
        .iter()
        .any(|choice| choice.value == PLAN_MODE)
}

/// Claude Code's mode for `approval`.
///
/// Falls back to `default` when Claude does not offer the mapped mode (auto mode unavailable for
/// the model, bypass refused as root): Claude then asks, and CresoEdit's own approval rules
/// answer. An empty `choices` list is trusted as offering every mode.
pub fn claude_mode_for(approval: ApprovalMode, choices: &[ConfigOptionChoice]) -> &'static str {
    let wanted = match approval {
        ApprovalMode::Ask => DEFAULT_MODE,
        ApprovalMode::Auto => AUTO_MODE,
        ApprovalMode::AutoApprove => BYPASS_MODE,
    };
    if choices.is_empty() || choices.iter().any(|choice| choice.value == wanted) {
        wanted
    } else {
        DEFAULT_MODE
    }
}

/// How often the sync sets the mode before it gives up until the next turn, approval change, or
/// plan exit (a Claude that keeps refusing a mode must not be asked in a loop).
const MAX_ATTEMPTS: u8 = 3;

/// Keeps a Claude session's permission mode in line with CresoEdit's approval mode.
///
/// The mode is set when the session connects, when the approval mode changes, when Claude leaves
/// plan mode, and whenever Claude reports another mode than the one the approval mode names (for
/// example after "allow all edits" in a permission prompt, or a mode set by another client): the
/// chat never runs more permissively than its approval control shows. Plan mode is the user's
/// choice and is kept. A mode Claude refuses is asked for at most [`MAX_ATTEMPTS`] times per turn.
#[derive(Debug, Clone)]
pub(crate) struct ClaudeModeSync {
    approval: ApprovalMode,
    mode: Option<ConfigOption>,
    pending: bool,
    attempts: u8,
    stuck_reported: bool,
}

impl ClaudeModeSync {
    /// Starts with `approval`; the mode is set as soon as Claude reports it.
    pub(crate) const fn new(approval: ApprovalMode) -> Self {
        Self {
            approval,
            mode: None,
            pending: true,
            attempts: 0,
            stuck_reported: false,
        }
    }

    /// Switches to `approval`; applied now, or when Claude leaves plan mode.
    pub(crate) const fn set_approval(&mut self, approval: ApprovalMode) {
        self.approval = approval;
        self.pending = true;
        self.attempts = 0;
        self.stuck_reported = false;
    }

    /// A new turn starts: a mode Claude refused before may be asked for again.
    pub(crate) const fn new_turn(&mut self) {
        self.attempts = 0;
        self.stuck_reported = false;
    }

    /// Records the options Claude reported on its own or in answer to the user.
    pub(crate) fn observe(&mut self, options: &[ConfigOption]) {
        if let Some(option) = claude_mode_option(options) {
            let previous = self.mode.replace(option.clone());
            let previous = previous.map(|opt| opt.current_value);
            self.note_change(previous.as_deref(), &option.current_value);
        }
    }

    /// Records a mode Claude reported without its option list (`current_mode_update`).
    pub(crate) fn observe_mode(&mut self, value: &str) {
        let Some(option) = self.mode.as_mut() else {
            return;
        };
        let previous = std::mem::replace(&mut option.current_value, value.to_owned());
        self.note_change(Some(&previous), value);
    }

    /// Records Claude's answer to a mode this sync asked for; it starts no new request.
    pub(crate) fn observe_answer(&mut self, options: &[ConfigOption]) {
        if let Some(option) = claude_mode_option(options) {
            self.mode = Some(option.clone());
        }
    }

    /// Records that Claude switched to `value` when its answer listed no options.
    pub(crate) fn applied(&mut self, value: &str) {
        if let Some(option) = self.mode.as_mut() {
            value.clone_into(&mut option.current_value);
        }
    }

    /// The mode could not be set: try again on the next report from Claude or command.
    pub(crate) const fn retry(&mut self) {
        self.pending = true;
    }

    /// Claude reported `value` after `previous`.
    fn note_change(&mut self, previous: Option<&str>, value: &str) {
        if previous == Some(value) {
            return;
        }
        if previous == Some(PLAN_MODE) {
            // Leaving plan mode starts over.
            self.attempts = 0;
            self.stuck_reported = false;
        }
        if value != PLAN_MODE {
            self.pending = true;
        }
    }

    /// The mode to set now, if any. Each trigger yields at most one request.
    pub(crate) fn next_request(&mut self) -> Option<&'static str> {
        if !self.pending {
            return None;
        }
        let option = self.mode.as_ref()?;
        if is_plan_active(option) {
            // Applied when Claude leaves plan mode.
            return None;
        }
        self.pending = false;
        let target = claude_mode_for(self.approval, &option.choices);
        if option.current_value == target || self.attempts >= MAX_ATTEMPTS {
            return None;
        }
        self.attempts = self.attempts.saturating_add(1);
        Some(target)
    }

    /// Once per turn: the mode Claude keeps although the approval mode names another, after the
    /// sync gave up asking.
    pub(crate) fn take_stuck(&mut self) -> Option<(String, &'static str)> {
        let option = self.mode.as_ref()?;
        let target = claude_mode_for(self.approval, &option.choices);
        let stuck = self.attempts >= MAX_ATTEMPTS
            && !self.stuck_reported
            && !is_plan_active(option)
            && option.current_value != target;
        if !stuck {
            return None;
        }
        self.stuck_reported = true;
        Some((option.current_value.clone(), target))
    }
}

/// The mode a `current_mode_update` session update names.
pub(crate) fn current_mode_update(update: &serde_json::Value) -> Option<&str> {
    (update
        .get("sessionUpdate")
        .and_then(serde_json::Value::as_str)
        == Some("current_mode_update"))
    .then(|| {
        update
            .get("currentModeId")
            .and_then(serde_json::Value::as_str)
    })
    .flatten()
}

/// What the user picked in the single permission control.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PermissionChoice {
    /// One of CresoEdit's approval modes.
    Approval(ApprovalMode),
    /// Claude Code's plan mode.
    Plan,
}

impl PermissionChoice {
    /// Parses a value of the [`PERMISSION_OPTION_ID`] option.
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            ASK_VALUE => Some(Self::Approval(ApprovalMode::Ask)),
            AUTO_VALUE => Some(Self::Approval(ApprovalMode::Auto)),
            FULL_AUTO_VALUE => Some(Self::Approval(ApprovalMode::AutoApprove)),
            PLAN_MODE => Some(Self::Plan),
            _ => None,
        }
    }

    /// Whether choosing this lets the agent act more on its own than `current` does.
    pub const fn raises_above(self, current: ApprovalMode) -> bool {
        const fn rank(mode: ApprovalMode) -> u8 {
            match mode {
                ApprovalMode::Ask => 0,
                ApprovalMode::Auto => 1,
                ApprovalMode::AutoApprove => 2,
            }
        }
        match self {
            Self::Approval(mode) => rank(mode) > rank(current),
            Self::Plan => false,
        }
    }

    /// Whether choosing this lets the agent act without asking (Auto or Full Auto).
    pub const fn grants_approvals(self) -> bool {
        matches!(
            self,
            Self::Approval(ApprovalMode::Auto | ApprovalMode::AutoApprove)
        )
    }
}

const fn approval_value(approval: ApprovalMode) -> &'static str {
    match approval {
        ApprovalMode::Ask => ASK_VALUE,
        ApprovalMode::Auto => AUTO_VALUE,
        ApprovalMode::AutoApprove => FULL_AUTO_VALUE,
    }
}

fn choice(value: &str, label: &str) -> ConfigOptionChoice {
    ConfigOptionChoice {
        value: value.to_owned(),
        label: label.to_owned(),
    }
}

/// The single permission control of a Claude chat: CresoEdit's approval modes plus plan mode when
/// Claude offers it. A Full Auto chat (Creso Pilot, its subagents) offers only Full Auto.
pub fn permission_option(
    approval: ApprovalMode,
    full_auto: bool,
    mode: Option<&ConfigOption>,
) -> ConfigOption {
    let approval = if full_auto {
        ApprovalMode::AutoApprove
    } else {
        approval
    };
    let plan_active = mode.is_some_and(is_plan_active);
    let mut choices = if full_auto {
        vec![choice(FULL_AUTO_VALUE, "Full Auto — approve everything")]
    } else {
        vec![
            choice(ASK_VALUE, "Ask — confirm every action"),
            choice(AUTO_VALUE, "Auto — auto-decide safe vs. risky"),
            choice(FULL_AUTO_VALUE, "Full Auto — approve everything"),
        ]
    };
    if !full_auto && mode.is_some_and(offers_plan) {
        choices.push(choice(PLAN_MODE, "Plan — plan before changing files"));
    }
    ConfigOption {
        id: PERMISSION_OPTION_ID.to_owned(),
        category: Some(PERMISSION_OPTION_ID.to_owned()),
        label: String::from("Permissions"),
        current_value: if plan_active && !full_auto {
            PLAN_MODE.to_owned()
        } else {
            approval_value(approval).to_owned()
        },
        choices,
    }
}

/// `options` as the Remote Companion shows them: a Claude chat's own mode is replaced by the
/// single permission control. Other providers' options are returned unchanged.
pub fn with_permission_option(
    provider: ProviderId,
    options: &[ConfigOption],
    approval: ApprovalMode,
    full_auto: bool,
) -> Vec<ConfigOption> {
    if provider != ProviderId::Claude {
        return options.to_vec();
    }
    let mode = claude_mode_option(options);
    let mut shown: Vec<ConfigOption> = options
        .iter()
        .filter(|opt| !is_claude_mode_option(provider, opt))
        .cloned()
        .collect();
    shown.push(permission_option(approval, full_auto, mode));
    shown
}

#[cfg(test)]
mod tests;
