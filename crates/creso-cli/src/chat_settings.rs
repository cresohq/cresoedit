//! The mode, model, and reasoning effort of the running chat, without a terminal or an agent.
//!
//! What is shown always comes from what the agent reported. Changes are returned as
//! [`SettingChange`]s that the caller sends to the agent.

use std::path::Path;

use creso_agents::claude_mode::{
    MODE_OPTION_ID, PLAN_MODE, PermissionChoice, claude_mode_for, claude_mode_option,
    is_plan_active, offers_plan,
};
use creso_agents::{
    AgentHub, ApprovalMode, ConfigOption, ConfigOptionChoice, LocalSessionId, ModelInfo,
    PermissionRequest, ProviderId, is_setting_error,
};

use crate::permissions::auto_approve_option_id;
use crate::sanitize::sanitize_line;

/// Shown when Full Auto is turned on.
pub(crate) const FULL_AUTO_WARNING: &str = "WARNING: Full Auto approves everything the agent wants to do, without asking. \
Leave it with `/mode ask`.";

pub(crate) const STILL_CONNECTING: &str = "The agent is still connecting. Try again in a moment.";

/// How much the agent may do without asking. The same modes as in the editor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ChatMode {
    Ask,
    Auto,
    Plan,
    FullAuto,
}

impl ChatMode {
    /// Every mode, in the order the list shows them.
    pub(crate) const ALL: [Self; 4] = [Self::Ask, Self::Auto, Self::Plan, Self::FullAuto];

    /// The value typed after `/mode` and `--mode`.
    pub(crate) const fn value(self) -> &'static str {
        match self {
            Self::Ask => "ask",
            Self::Auto => "auto",
            Self::Plan => "plan",
            Self::FullAuto => "full-auto",
        }
    }

    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Ask => "Ask",
            Self::Auto => "Auto",
            Self::Plan => "Plan",
            Self::FullAuto => "Full Auto",
        }
    }

    pub(crate) const fn description(self) -> &'static str {
        match self {
            Self::Ask => "asks before commands, edits, and other tools",
            Self::Auto => "allows safe actions, asks for risky ones",
            Self::Plan => "plans before it changes files",
            Self::FullAuto => "approves everything without asking",
        }
    }

    /// Reads a typed mode; `Full Auto`, `full_auto`, and `full-auto` are the same.
    pub(crate) fn parse(raw: &str) -> Option<Self> {
        let value = raw.trim().to_ascii_lowercase().replace([' ', '-'], "_");
        if value == "fullauto" {
            return Some(Self::FullAuto);
        }
        PermissionChoice::parse(&value).map(|choice| match choice {
            PermissionChoice::Approval(approval) => Self::from(approval),
            PermissionChoice::Plan => Self::Plan,
        })
    }

    /// The approval rules of this mode. They also apply once a plan is accepted.
    pub(crate) const fn approval(self) -> ApprovalMode {
        match self {
            Self::Ask | Self::Plan => ApprovalMode::Ask,
            Self::Auto => ApprovalMode::Auto,
            Self::FullAuto => ApprovalMode::AutoApprove,
        }
    }
}

impl From<ApprovalMode> for ChatMode {
    fn from(approval: ApprovalMode) -> Self {
        match approval {
            ApprovalMode::Ask => Self::Ask,
            ApprovalMode::Auto => Self::Auto,
            ApprovalMode::AutoApprove => Self::FullAuto,
        }
    }
}

/// Whether chats with `provider` can plan first.
pub(crate) fn has_plan_mode(provider: ProviderId) -> bool {
    provider == ProviderId::Claude
}

/// The values of `modes` as the user types them.
pub(crate) fn mode_values(modes: &[ChatMode]) -> String {
    let values: Vec<&str> = modes.iter().map(|mode| mode.value()).collect();
    values.join(", ")
}

/// Why `provider` cannot run in plan mode.
pub(crate) fn no_plan_mode(provider: ProviderId) -> String {
    format!(
        "{} has no plan mode. Available: {}.",
        provider.display_name(),
        mode_values(&[ChatMode::Ask, ChatMode::Auto, ChatMode::FullAuto])
    )
}

/// One change the agent has to be told about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SettingChange {
    /// The approval rules changed.
    Approval(ApprovalMode),
    /// An option the agent reported gets another value.
    Option { id: String, value: String },
}

impl SettingChange {
    /// Sends the change to the session `local_id`.
    pub(crate) fn send(self, hub: &AgentHub, local_id: LocalSessionId) -> Result<(), String> {
        match self {
            Self::Approval(mode) => hub.set_approval_mode(local_id, mode),
            Self::Option { id, value } => hub.set_config_option(local_id, id, value),
        }
        .map_err(|err| err.to_string())
    }
}

/// What follows from something the agent reported.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Outcome {
    pub(crate) changes: Vec<SettingChange>,
    /// What the user has to know because it is not what they chose.
    pub(crate) notices: Vec<String>,
}

/// Mode, model, and effort of one chat.
#[derive(Debug)]
pub(crate) struct ChatSettings {
    provider: ProviderId,
    /// The approval rules. In plan mode, the ones that apply once the plan is accepted.
    approval: ApprovalMode,
    /// The approval rules the first session was started with.
    launched: ApprovalMode,
    /// A mode that was chosen and that the agent has not confirmed yet.
    wanted: Option<ChatMode>,
    connected: bool,
    options: Vec<ConfigOption>,
    models: Vec<ModelInfo>,
    /// An effort chosen before the agent told which ones it has.
    start_effort: Option<String>,
    /// Options shown with their new value before the agent confirmed it, and their old value.
    unconfirmed: Vec<(String, String)>,
}

impl Default for ChatSettings {
    fn default() -> Self {
        Self::new(ProviderId::Codex, ChatMode::Ask, None)
    }
}

impl ChatSettings {
    pub(crate) const fn new(
        provider: ProviderId,
        mode: ChatMode,
        start_effort: Option<String>,
    ) -> Self {
        Self {
            provider,
            approval: mode.approval(),
            launched: mode.approval(),
            wanted: match mode {
                ChatMode::Plan => Some(ChatMode::Plan),
                _ => None,
            },
            connected: false,
            options: Vec::new(),
            models: Vec::new(),
            start_effort,
            unconfirmed: Vec::new(),
        }
    }

    /// The approval rules a session of this chat starts with.
    pub(crate) const fn approval(&self) -> ApprovalMode {
        self.approval
    }

    /// The approval rules for subagents: they never change files for a chat that only plans.
    pub(crate) fn subagent_approval(&self) -> ApprovalMode {
        if self.plans() {
            ApprovalMode::Ask
        } else {
            self.approval
        }
    }

    /// Whether messages have to wait for the connection, because something chosen before it
    /// must apply to them.
    pub(crate) fn holds_messages(&self) -> bool {
        let changed = self.approval != self.launched;
        !self.connected && (changed || self.wanted.is_some() || self.start_effort.is_some())
    }

    /// The chat goes on with a new session, which reports its own models and options.
    pub(crate) fn switch_to(&mut self, provider: ProviderId) {
        self.wanted = self.plans().then_some(ChatMode::Plan);
        self.provider = provider;
        self.connected = false;
        self.options.clear();
        self.models.clear();
        self.unconfirmed.clear();
    }

    /// The session is connected and reported `models` and `options`.
    pub(crate) fn connect(&mut self, models: &[ModelInfo], options: &[ConfigOption]) -> Outcome {
        self.connected = true;
        self.models = models.to_vec();
        self.options = options.to_vec();
        let mut outcome = Outcome::default();
        if self.wanted == Some(ChatMode::Plan) && !self.offers_plan() {
            self.lose_plan(&mut outcome);
        } else {
            // The mode may have changed since the session was started.
            outcome.changes.push(SettingChange::Approval(self.approval));
            if self.wanted == Some(ChatMode::Plan) {
                outcome
                    .changes
                    .push(option_change(MODE_OPTION_ID, PLAN_MODE));
            }
        }
        if let Some(effort) = self.start_effort.take() {
            match self.set_effort(&effort) {
                Ok(change) => outcome.changes.extend(change),
                Err(message) => outcome.notices.push(message),
            }
        }
        self.keep_effort_valid(&mut outcome);
        outcome
    }

    /// The agent reported its options again.
    pub(crate) fn observe(&mut self, options: &[ConfigOption]) -> Outcome {
        let mut outcome = Outcome::default();
        let planned = self.plan_active();
        self.options = options.to_vec();
        self.unconfirmed.clear();
        if (planned || self.wanted == Some(ChatMode::Plan)) && !self.offers_plan() {
            self.lose_plan(&mut outcome);
        }
        if self.wanted == Some(self.mode()) {
            self.wanted = None;
        }
        self.keep_effort_valid(&mut outcome);
        outcome
    }

    /// Records an error of the agent. Returns whether it only says that a setting did not change.
    pub(crate) fn note_error(&mut self, message: &str) -> bool {
        if !is_setting_error(message) {
            return false;
        }
        self.wanted = None;
        for (id, old) in std::mem::take(&mut self.unconfirmed) {
            self.show_value(&id, old);
        }
        true
    }

    fn lose_plan(&mut self, outcome: &mut Outcome) {
        self.wanted = None;
        self.approval = ApprovalMode::Ask;
        outcome.changes.push(SettingChange::Approval(self.approval));
        let name = self
            .model_label()
            .filter(|_| has_plan_mode(self.provider))
            .unwrap_or_else(|| self.provider.display_name().to_owned());
        outcome
            .notices
            .push(format!("{name} has no plan mode. The chat is back in Ask."));
    }

    // Mode

    fn claude_mode(&self) -> Option<&ConfigOption> {
        claude_mode_option(&self.options).filter(|_| self.provider == ProviderId::Claude)
    }

    fn plan_active(&self) -> bool {
        self.claude_mode().is_some_and(is_plan_active)
    }

    /// Whether the chat plans, or will as soon as the agent confirms it.
    fn plans(&self) -> bool {
        self.wanted
            .map_or_else(|| self.plan_active(), |mode| mode == ChatMode::Plan)
    }

    fn offers_plan(&self) -> bool {
        if self.connected {
            self.claude_mode().is_some_and(offers_plan)
        } else {
            has_plan_mode(self.provider)
        }
    }

    /// The mode that is really active: what the agent runs in, and at least what CresoEdit
    /// approves on its own.
    pub(crate) fn mode(&self) -> ChatMode {
        let agent = self.claude_mode().map(|mode| mode.current_value.as_str());
        match (agent, self.approval) {
            (Some(PLAN_MODE), _) => ChatMode::Plan,
            (Some(mode), approval) => {
                let runs_in = |approval| mode == claude_mode_for(approval, &[]);
                if approval == ApprovalMode::AutoApprove || runs_in(ApprovalMode::AutoApprove) {
                    ChatMode::FullAuto
                } else if approval == ApprovalMode::Auto || runs_in(ApprovalMode::Auto) {
                    ChatMode::Auto
                } else {
                    ChatMode::Ask
                }
            }
            (None, approval) => ChatMode::from(approval),
        }
    }

    /// The chosen mode while the agent still runs in another one.
    pub(crate) fn pending_mode(&self) -> Option<ChatMode> {
        self.wanted.filter(|wanted| *wanted != self.mode())
    }

    /// The modes this chat can switch to.
    pub(crate) fn modes(&self) -> Vec<ChatMode> {
        ChatMode::ALL
            .into_iter()
            .filter(|mode| *mode != ChatMode::Plan || self.offers_plan())
            .collect()
    }

    /// The mode Shift+Tab goes to after `from`. Never Full Auto.
    pub(crate) fn mode_after(&self, from: ChatMode) -> ChatMode {
        match from {
            ChatMode::Ask => ChatMode::Auto,
            ChatMode::Auto if self.offers_plan() => ChatMode::Plan,
            ChatMode::Auto | ChatMode::Plan | ChatMode::FullAuto => ChatMode::Ask,
        }
    }

    /// Switches to `mode`. Before the connection there is nothing to send yet.
    pub(crate) fn set_mode(&mut self, mode: ChatMode) -> Result<Vec<SettingChange>, String> {
        if mode == ChatMode::Plan && !self.offers_plan() {
            return Err(no_plan_mode(self.provider));
        }
        let leaves_plan = self.plan_active() || self.wanted == Some(ChatMode::Plan);
        if mode != ChatMode::Plan {
            self.approval = mode.approval();
        } else if self.approval == ApprovalMode::AutoApprove {
            // Accepting a plan is no choice for Full Auto.
            self.approval = ApprovalMode::Ask;
        }
        self.wanted = Some(mode).filter(|mode| *mode != self.mode());
        if !self.connected {
            return Ok(Vec::new());
        }
        let mut changes = vec![SettingChange::Approval(self.approval)];
        if mode == ChatMode::Plan {
            changes.push(option_change(MODE_OPTION_ID, PLAN_MODE));
        } else if leaves_plan && let Some(option) = self.claude_mode() {
            let value = claude_mode_for(self.approval, &option.choices);
            changes.push(option_change(MODE_OPTION_ID, value));
        }
        Ok(changes)
    }

    /// The answer when the mode allows `request` without asking the user, by the editor's rules.
    pub(crate) fn auto_answer(
        &self,
        request: &PermissionRequest,
        cwd: &Path,
        from_subagent: bool,
    ) -> Option<String> {
        let approval = if from_subagent {
            self.subagent_approval()
        } else {
            self.approval
        };
        if !request.can_auto_approve(approval, Some(cwd)) {
            return None;
        }
        // Allowing it once keeps a later switch back to Ask effective.
        auto_approve_option_id(request).or_else(|| request.auto_approve_option())
    }

    // Model and effort

    fn option(&self, wanted: fn(&ConfigOption) -> bool) -> Option<&ConfigOption> {
        self.options.iter().find(|option| wanted(option))
    }

    pub(crate) fn models(&self) -> &[ModelInfo] {
        &self.models
    }

    /// ID of the model in use, once the agent reported it.
    pub(crate) fn model_id(&self) -> Option<&str> {
        self.option(ConfigOption::is_model_option)
            .map(|option| option.current_value.as_str())
            .filter(|id| !id.is_empty())
    }

    /// Name of the model in use, once the agent reported it.
    pub(crate) fn model_label(&self) -> Option<String> {
        let id = self.model_id()?;
        let info = self.models.iter().find(|model| model.id == id);
        let name = info.map(|model| model.display_name.as_str()).or_else(|| {
            let option = self.option(ConfigOption::is_model_option)?;
            choice_label(&option.choices, id)
        });
        Some(sanitize_line(
            name.filter(|name| !name.trim().is_empty()).unwrap_or(id),
        ))
    }

    /// Switches to the model `id`.
    pub(crate) fn set_model(&mut self, wanted: &str) -> Result<SettingChange, String> {
        if !self.connected {
            return Err(String::from(STILL_CONNECTING));
        }
        let known = self.models.iter().find(|model| {
            model.id.eq_ignore_ascii_case(wanted) || model.display_name.eq_ignore_ascii_case(wanted)
        });
        let value = match known {
            Some(model) => model.id.clone(),
            None if self.models.is_empty() => wanted.to_owned(),
            None => {
                let ids: Vec<&str> = self.models.iter().map(|model| model.id.as_str()).collect();
                return Err(format!(
                    "Unknown model '{wanted}'. Available: {}.",
                    sanitize_line(&ids.join(", "))
                ));
            }
        };
        let id = self
            .option(ConfigOption::is_model_option)
            .map_or_else(|| String::from("model"), |option| option.id.clone());
        Ok(self.change_option(id, value))
    }

    /// Why there are no efforts to choose from.
    pub(crate) fn no_efforts(&self) -> String {
        if self.connected {
            format!("{} has no effort levels.", self.model_or_agent())
        } else {
            String::from(STILL_CONNECTING)
        }
    }

    fn effort_option(&self) -> Option<&ConfigOption> {
        let offers = |option: &&ConfigOption| {
            option.is_thought_option() && !option.is_model_option() && !option.choices.is_empty()
        };
        // A model can have a level and an on/off switch for thinking.
        self.options
            .iter()
            .filter(offers)
            .min_by_key(|option| option.choices.len() <= 2)
    }

    /// The efforts of the model in use, as the agent reported them.
    pub(crate) fn efforts(&self) -> &[ConfigOptionChoice] {
        let Some(option) = self.effort_option() else {
            return &[];
        };
        self.model_info()
            .map(|model| model.efforts.as_slice())
            .filter(|efforts| !efforts.is_empty())
            .unwrap_or(&option.choices)
    }

    fn model_info(&self) -> Option<&ModelInfo> {
        let id = self.model_id()?;
        self.models.iter().find(|model| model.id == id)
    }

    /// Value of the effort in use.
    pub(crate) fn effort_value(&self) -> Option<&str> {
        self.effort_option()
            .map(|option| option.current_value.as_str())
            .filter(|value| !value.is_empty())
    }

    /// The effort in use as it is shown next to the model.
    pub(crate) fn effort_label(&self) -> Option<String> {
        let value = self.effort_value()?;
        let label = choice_label(self.efforts(), value).unwrap_or(value);
        let label = sanitize_line(label).to_lowercase();
        // Next to the model, the bare word would look like the name of a model.
        Some(if label == "default" {
            String::from("default effort")
        } else {
            label
        })
    }

    /// Sets the effort. `None` when it is applied once the agent is connected.
    pub(crate) fn set_effort(&mut self, wanted: &str) -> Result<Option<SettingChange>, String> {
        let wanted = wanted.trim();
        if !self.connected {
            self.start_effort = Some(wanted.to_owned());
            return Ok(None);
        }
        let efforts = self.efforts();
        if efforts.is_empty() {
            return Err(self.no_efforts());
        }
        let value = efforts
            .iter()
            .find(|effort| {
                effort.value.eq_ignore_ascii_case(wanted)
                    || effort.label.eq_ignore_ascii_case(wanted)
            })
            .map(|effort| effort.value.clone());
        let Some(value) = value else {
            let values: Vec<&str> = efforts.iter().map(|effort| effort.value.as_str()).collect();
            return Err(format!(
                "Unknown effort '{wanted}'. {} has: {}.",
                self.model_or_agent(),
                sanitize_line(&values.join(", "))
            ));
        };
        let id = self.effort_option().map(|option| option.id.clone());
        Ok(id.map(|id| self.change_option(id, value)))
    }

    pub(crate) fn model_or_agent(&self) -> String {
        self.model_label()
            .unwrap_or_else(|| self.provider.display_name().to_owned())
    }

    /// A model that does not have the current effort runs with the one it recommends.
    fn keep_effort_valid(&mut self, outcome: &mut Outcome) {
        let Some(model) = self
            .model_info()
            .filter(|model| self.effort_option().is_some() && !model.efforts.is_empty())
        else {
            return;
        };
        let offers = |value: &str| model.efforts.iter().any(|effort| effort.value == value);
        if self.effort_value().is_some_and(offers) {
            return;
        }
        let recommended = model.default_effort.clone().filter(|value| offers(value));
        let first = || model.efforts.first().map(|effort| effort.value.clone());
        let Some(value) = recommended.or_else(first) else {
            return;
        };
        if let Ok(Some(change)) = self.set_effort(&value) {
            outcome.changes.push(change);
            outcome.notices.push(format!(
                "{} does not have the effort used before. It is now {value}.",
                self.model_or_agent()
            ));
        }
    }

    /// Shows the new value at once: not every agent reports its options after a change.
    fn change_option(&mut self, id: String, value: String) -> SettingChange {
        if let Some(old) = self.show_value(&id, value.clone()) {
            self.unconfirmed.push((id.clone(), old));
        }
        SettingChange::Option { id, value }
    }

    fn show_value(&mut self, id: &str, value: String) -> Option<String> {
        let option = self.options.iter_mut().find(|option| option.id == id)?;
        Some(std::mem::replace(&mut option.current_value, value))
    }
}

fn option_change(id: &str, value: &str) -> SettingChange {
    SettingChange::Option {
        id: id.to_owned(),
        value: value.to_owned(),
    }
}

fn choice_label<'a>(choices: &'a [ConfigOptionChoice], value: &str) -> Option<&'a str> {
    choices
        .iter()
        .find(|choice| choice.value == value)
        .map(|choice| choice.label.as_str())
        .filter(|label| !label.trim().is_empty())
}

#[cfg(test)]
mod tests;
