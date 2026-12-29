//! The mode, model, and reasoning effort of the running chat, without a terminal or an agent.
//!
//! What is shown always comes from what the chat reported, which other programs change as well.
//! Changes are returned as [`SettingChange`]s that the caller sends to it.

use std::sync::Arc;

use creso_agents::claude_mode::{
    PLAN_MODE, PermissionChoice, claude_mode_for, claude_mode_option, is_plan_active, offers_plan,
};
use creso_agents::{
    AgentRunState, ApprovalMode, ConfigOption, ConfigOptionChoice, ModelInfo, ProviderId,
    is_setting_error,
};
use creso_chats_client::chat::ChatInfo;
use creso_chats_client::protocol::{ChatAction, OwnStart};
use creso_chats_client::words::ChatError;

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

/// One change the chat has to be told about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SettingChange {
    /// The approval rules changed. This ends a plan mode as well.
    Approval(ApprovalMode),
    /// The agent plans first.
    Plan,
    /// An option the agent reported gets another value.
    Option { id: String, value: String },
}

impl From<SettingChange> for ChatAction {
    fn from(change: SettingChange) -> Self {
        match change {
            SettingChange::Approval(mode) => Self::OwnApproval { mode },
            SettingChange::Plan => Self::PlanMode { plan: true },
            SettingChange::Option { id, value } => Self::SetOption {
                option_id: id,
                value,
                only_chat: true,
            },
        }
    }
}

/// What follows from something the chat reported.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Outcome {
    pub(crate) changes: Vec<SettingChange>,
    /// What the user has to know because it is not what they chose.
    pub(crate) notices: Vec<String>,
}

/// What was chosen while no agent could take it.
#[derive(Debug, Default)]
struct Waiting {
    plan: bool,
    model: Option<String>,
    effort: Option<String>,
}

/// Mode, model, and effort of one chat.
#[derive(Debug)]
pub(crate) struct ChatSettings {
    provider: ProviderId,
    /// The approval rules. In plan mode, the ones that apply once the plan is accepted.
    approval: ApprovalMode,
    /// A mode that was chosen and that the agent has not confirmed yet.
    wanted: Option<ChatMode>,
    /// The agent runs and told what it offers.
    connected: bool,
    options: Arc<Vec<ConfigOption>>,
    models: Arc<[ModelInfo]>,
    waiting: Waiting,
    /// The effort the chat was started with. The agent may not have it.
    started_with: Option<String>,
    /// The user chose another model, which may not have the effort in use.
    model_changed: bool,
}

impl ChatSettings {
    /// What was chosen for a chat that does not run yet. Without a `mode`, it keeps its own.
    pub(crate) fn new(
        provider: ProviderId,
        mode: Option<ChatMode>,
        model: Option<String>,
        effort: Option<String>,
    ) -> Self {
        let plan = mode == Some(ChatMode::Plan);
        Self {
            provider,
            approval: mode.unwrap_or(ChatMode::Ask).approval(),
            wanted: plan.then_some(ChatMode::Plan),
            connected: false,
            options: Arc::default(),
            models: Arc::default(),
            waiting: Waiting {
                plan,
                model,
                effort,
            },
            started_with: None,
            model_changed: false,
        }
    }

    /// The settings a new chat starts with: those chosen, or those of the chat before it.
    pub(crate) fn start(&mut self) -> (Option<String>, OwnStart) {
        let plan = self.plans();
        let model = self.waiting.model.take();
        let model = model.or_else(|| self.model_id().map(str::to_owned));
        let effort = self.waiting.effort.take();
        let effort = effort.or_else(|| self.effort_value().map(str::to_owned));
        self.waiting.plan = false;
        self.started_with.clone_from(&effort);
        self.wanted = plan.then_some(ChatMode::Plan);
        self.connected = false;
        self.options = Arc::default();
        self.models = Arc::default();
        let own = OwnStart {
            approval: Some(self.approval),
            plan,
            effort,
            ..OwnStart::default()
        };
        (model, own)
    }

    /// The chat did not start: the next one gets the same.
    pub(crate) fn not_started(&mut self, model: Option<String>) {
        self.waiting = Waiting {
            plan: self.wanted == Some(ChatMode::Plan),
            model,
            effort: self.started_with.take(),
        };
    }

    /// Another chat is shown, which has its own settings.
    pub(crate) fn show(&mut self, provider: ProviderId) {
        *self = Self::new(provider, None, None, None);
    }

    /// The chat that is opened first is one of `provider`. Returns what it cannot do.
    pub(crate) fn adopt(&mut self, provider: ProviderId) -> Option<String> {
        self.provider = provider;
        if !self.waiting.plan || has_plan_mode(provider) {
            return None;
        }
        self.waiting.plan = false;
        self.wanted = None;
        Some(no_plan_mode(provider))
    }

    pub(crate) const fn provider(&self) -> ProviderId {
        self.provider
    }

    /// Whether messages have to wait for the connection, because something chosen before it
    /// must apply to them.
    pub(crate) const fn holds_messages(&self) -> bool {
        let waiting = &self.waiting;
        !self.connected && (waiting.plan || waiting.model.is_some() || waiting.effort.is_some())
    }

    pub(crate) const fn is_connected(&self) -> bool {
        self.connected
    }

    /// Takes over what is known about the chat, which answers its agent by `approval`.
    pub(crate) fn follow(&mut self, info: &ChatInfo, approval: ApprovalMode) -> Outcome {
        let mut outcome = Outcome::default();
        let mut planned = self.plans();
        self.approval = approval;
        let is_other = self.provider != info.provider;
        if is_other {
            self.provider = info.provider;
            self.wanted = None;
            if planned && !has_plan_mode(self.provider) {
                planned = false;
                self.lose_plan(&mut outcome);
            }
        }
        let connected = info.hub_connected
            && match info.run_state {
                AgentRunState::Connecting => false,
                AgentRunState::Error => self.connected && !is_other,
                _ => true,
            };
        let was_connected = std::mem::replace(&mut self.connected, connected);
        let is_known =
            Arc::ptr_eq(&self.options, &info.config_options) || self.options == info.config_options;
        self.options = Arc::clone(&info.config_options);
        self.models = Arc::clone(&info.models);
        if connected && (!is_known || !was_connected) {
            if (planned || self.wanted == Some(ChatMode::Plan)) && !self.offers_plan() {
                self.lose_plan(&mut outcome);
            }
            if std::mem::take(&mut self.model_changed) {
                self.keep_effort_valid(&mut outcome);
            }
        }
        if connected && !was_connected {
            self.connect(&mut outcome);
        }
        if self.wanted == Some(self.mode()) {
            self.wanted = None;
        }
        outcome
    }

    /// Sets what was chosen before the agent told what it offers.
    fn connect(&mut self, outcome: &mut Outcome) {
        let waiting = std::mem::take(&mut self.waiting);
        if waiting.plan && self.wanted == Some(ChatMode::Plan) {
            outcome.changes.push(SettingChange::Plan);
        }
        if let Some(model) = waiting.model {
            match self.set_model(&model) {
                Ok(change) => outcome.changes.extend(change),
                Err(message) => outcome.notices.push(message),
            }
        }
        if let Some(effort) = waiting.effort {
            match self.set_effort(&effort) {
                Ok(change) => outcome.changes.extend(change),
                Err(message) => outcome.notices.push(message),
            }
        }
        // The chat has it already, if its model does.
        if let Some(effort) = self.started_with.take()
            && let Err(message) = self.find_effort(&effort)
        {
            outcome.notices.push(message);
        }
    }

    /// Records an error of the agent. Returns whether it only says that a setting did not change.
    pub(crate) fn note_error(&mut self, error: &ChatError) -> bool {
        let is_setting = matches!(error, ChatError::Message(message) if is_setting_error(message));
        if is_setting {
            self.wanted = None;
        }
        is_setting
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

    /// Switches to `mode`. A plan mode waits until the agent is connected.
    pub(crate) fn set_mode(&mut self, mode: ChatMode) -> Result<Vec<SettingChange>, String> {
        if mode == ChatMode::Plan && !self.offers_plan() {
            return Err(no_plan_mode(self.provider));
        }
        let before = self.approval;
        if mode != ChatMode::Plan {
            self.approval = mode.approval();
        } else if self.approval == ApprovalMode::AutoApprove {
            // Accepting a plan is no choice for Full Auto.
            self.approval = ApprovalMode::Ask;
        }
        self.wanted = Some(mode).filter(|mode| *mode != self.mode());
        self.waiting.plan = !self.connected && mode == ChatMode::Plan;
        let mut changes = Vec::new();
        if mode != ChatMode::Plan || self.approval != before {
            changes.push(SettingChange::Approval(self.approval));
        }
        if mode == ChatMode::Plan && self.connected {
            changes.push(SettingChange::Plan);
        }
        Ok(changes)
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

    /// Switches to the model `wanted`. `None` when it is applied once the agent is connected.
    pub(crate) fn set_model(&mut self, wanted: &str) -> Result<Option<SettingChange>, String> {
        if !self.connected {
            self.waiting.model = Some(wanted.to_owned());
            return Ok(None);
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
        self.model_changed = true;
        Ok(Some(self.change_option(id, value)))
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
            self.waiting.effort = Some(wanted.to_owned());
            return Ok(None);
        }
        let value = self.find_effort(wanted)?;
        let id = self.effort_option().map(|option| option.id.clone());
        Ok(id.map(|id| self.change_option(id, value)))
    }

    /// The value of the effort `wanted`, if the model in use has it.
    fn find_effort(&self, wanted: &str) -> Result<String, String> {
        let efforts = self.efforts();
        if efforts.is_empty() {
            return Err(self.no_efforts());
        }
        let found = efforts.iter().find(|effort| {
            effort.value.eq_ignore_ascii_case(wanted) || effort.label.eq_ignore_ascii_case(wanted)
        });
        found.map(|effort| effort.value.clone()).ok_or_else(|| {
            let values: Vec<&str> = efforts.iter().map(|effort| effort.value.as_str()).collect();
            format!(
                "Unknown effort '{wanted}'. {} has: {}.",
                self.model_or_agent(),
                sanitize_line(&values.join(", "))
            )
        })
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

    /// Shows the new value at once, until the chat reports it.
    fn change_option(&mut self, id: String, value: String) -> SettingChange {
        let options = Arc::make_mut(&mut self.options);
        if let Some(option) = options.iter_mut().find(|option| option.id == id) {
            option.current_value.clone_from(&value);
        }
        SettingChange::Option { id, value }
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
