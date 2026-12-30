//! What one chat does in its own way: what it starts with, and messages that allow the agent
//! everything.

use creso_agents::claude_mode::{
    MODE_OPTION_ID, PLAN_MODE, claude_mode_option, is_plan_active, offers_plan,
};
use creso_agents::{PermissionRequest, ProviderId};
use creso_chats_client::chat::{Unasked, allows_once, asked_for};
use creso_chats_client::protocol::OwnStart;

use super::AgentSessionState;

/// What is set as soon as the agent told what it offers.
#[derive(Debug, Default)]
pub(crate) struct OnConnect {
    plan: bool,
    effort: Option<String>,
}

/// Whether the agent asks during the next turn.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Asks {
    #[default]
    Yes,
    No,
    /// The turn goes on with what the last message wants.
    AsBefore,
}

impl AgentSessionState {
    /// The chat starts with `own` instead of what its project prefers.
    pub(crate) fn start_alone(&mut self, own: OwnStart, environment: Vec<(String, String)>) {
        self.approval = own.approval;
        self.on_connect = OnConnect {
            plan: own.plan,
            effort: own.effort,
        };
        if own.delegates == Some(true) {
            self.delegation.enabled = true;
        }
        self.use_terminal_environment(environment);
    }

    /// The agent runs in the environment of the terminal it is used from. That of a run
    /// (Creso Pilot, a routine) stays.
    pub(crate) fn use_terminal_environment(&mut self, environment: Vec<(String, String)>) {
        if self.run_env.is_empty() || self.is_terminal_env {
            self.is_terminal_env = !environment.is_empty();
            self.run_env = environment;
        }
    }

    /// The options to set now that the agent told what it offers.
    pub(crate) fn take_on_connect(&mut self) -> Vec<(String, String)> {
        let OnConnect { plan, effort } = std::mem::take(&mut self.on_connect);
        let mut set = Vec::new();
        if let Some(effort) = effort {
            let options = self.config_options.iter();
            let level = options.filter(|option| option.is_thought_option());
            let level = level.flat_map(|option| option.choices.iter().map(move |c| (option, c)));
            let mut level = level.filter(|(_, choice)| choice.value.eq_ignore_ascii_case(&effort));
            if let Some((option, choice)) = level.next()
                && option.current_value != choice.value
            {
                set.push((option.id.clone(), choice.value.clone()));
            }
        }
        if plan
            && self.provider == ProviderId::Claude
            && claude_mode_option(&self.config_options)
                .is_some_and(|mode| offers_plan(mode) && !is_plan_active(mode))
        {
            set.push((MODE_OPTION_ID.to_owned(), PLAN_MODE.to_owned()));
        }
        set
    }

    /// The CLI ends. A chat with its own mode goes on in plan mode with the next one, and nothing
    /// is allowed any more without asking.
    pub(crate) fn end_of_agent(&mut self) {
        self.unasked = None;
        self.on_connect.plan |= self.approval.is_some()
            && self.provider == ProviderId::Claude
            && claude_mode_option(&self.config_options).is_some_and(is_plan_active);
    }

    /// The turn that starts allows the agent as much as its message does.
    pub(crate) fn begin_asking(&mut self) {
        match std::mem::take(&mut self.next_asks) {
            Asks::Yes => self.unasked = None,
            Asks::No => self.unasked = Some(Unasked::default()),
            Asks::AsBefore => {}
        }
    }

    /// The waiting message `id` is the next one.
    pub(crate) fn next_is_queued(&mut self, id: u64) {
        self.next_asks = if self.unasked_prompts.remove(&id) {
            Asks::No
        } else {
            Asks::Yes
        };
    }

    /// Marks the waiting message `id` as one that allows the agent everything, or not.
    pub(crate) fn mark_unasked(&mut self, id: u64, unasked: bool) {
        if unasked {
            self.unasked_prompts.insert(id);
        } else {
            // Without a change nothing is reported.
            if self.unasked_prompts.contains(&id) {
                self.unasked_prompts.remove(&id);
            }
        }
    }

    /// The option that allows `request` without asking, if the running message wants that.
    pub(crate) fn allow_unasked(&mut self, request: &PermissionRequest) -> Option<String> {
        self.unasked.as_ref()?;
        let option = allows_once(request)?.to_owned();
        let what = asked_for(request);
        self.unasked.as_mut()?.note(&what);
        Some(option)
    }
}

#[cfg(test)]
mod tests;
