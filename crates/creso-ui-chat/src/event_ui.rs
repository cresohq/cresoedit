//! Window-side handlers for approval actions.

use creso_agents::{AgentPlan, PermissionRequest};
use creso_chats_client::copy::ChatKey;
use creso_chats_client::protocol::{ChatAction, Command, RestoringChat};

use crate::{Chat, ChatContext};

/// The chat whose agent asks something.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Asking {
    Open(ChatKey),
    /// An archived chat that is being restored: it joins the open chats only once its agent has
    /// loaded it.
    Restoring(String),
}

impl Asking {
    /// A number for the ids of elements.
    pub(crate) const fn number(&self) -> u64 {
        match self {
            Self::Open(key) => key.number(),
            Self::Restoring(_) => ChatKey::PREVIEW.number(),
        }
    }
}

/// What the agent of a chat that is being restored asks.
pub(crate) enum RestorePrompt<'a> {
    Permission(&'a PermissionRequest),
    Plan(&'a AgentPlan),
}

impl<'a> RestorePrompt<'a> {
    pub(crate) fn of(chat: &'a RestoringChat) -> Option<Self> {
        let permission = chat.permission.as_ref().map(Self::Permission);
        permission.or_else(|| chat.plan.as_ref().map(Self::Plan))
    }
}

impl Chat {
    /// Answers the agent of `chat`. If that fails, the window says why.
    fn answer_agent(&self, chat: &Asking, action: ChatAction, cx: &mut ChatContext<'_>) {
        match chat {
            Asking::Open(key) => cx.act_or_say(*key, action),
            Asking::Restoring(chat_id) => {
                let command = Command::Chat {
                    project: self.bound_agent_cwd(cx),
                    chat_id: chat_id.clone(),
                    action,
                };
                cx.ask(command, |this, answer, cx| {
                    if let Err(error) = answer {
                        this.report_error(error.text());
                        cx.notify();
                    }
                });
            }
        }
    }

    /// Sends the user's approval decision back to the paused agent subprocess.
    pub(crate) fn respond_agent_permission(
        &self,
        chat: &Asking,
        request_id: String,
        option_id: String,
        cx: &mut ChatContext<'_>,
    ) {
        let action = ChatAction::AnswerPermission {
            request_id,
            option_id,
        };
        self.answer_agent(chat, action, cx);
    }

    /// Accepts or rejects plan `request_id` (`cursor/create_plan`).
    pub(crate) fn respond_agent_plan(
        &self,
        chat: &Asking,
        request_id: &str,
        accepted: bool,
        cx: &mut ChatContext<'_>,
    ) {
        let action = ChatAction::AnswerPlan {
            request_id: request_id.to_owned(),
            accepted,
            reason: None,
        };
        self.answer_agent(chat, action, cx);
    }

    /// Turns delegation to other agents on or off for one chat.
    pub(crate) fn set_agent_chat_delegation(
        &mut self,
        chat_key: ChatKey,
        enabled: bool,
        cx: &mut ChatContext<'_>,
    ) {
        cx.act_or_say(chat_key, ChatAction::Delegate { enabled });
        self.set_info(if enabled {
            tr!("agents.event_ui.delegation_on_for_this_chat_applies")
        } else {
            tr!("agents.event_ui.delegation_off_for_this_chat")
        });
        cx.notify();
    }
}
