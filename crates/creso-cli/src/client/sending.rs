//! What goes to the chat: messages, answers, and settings. All of it waits here until there is a
//! chat that can take it.

use std::collections::BTreeSet;

use creso_agents::{ChatMessageRole, PermissionRequest};
use creso_chats_client::copy::{ChatCopy, ChatKey};
use creso_chats_client::protocol::{Answer, ChatAction, Command, SendMode};
use creso_chats_client::words::ChatError;

use super::choosing::ChatList;
use super::{Client, Event, Goal, Interrupted, Link};
use crate::chat_settings::SettingChange;
use crate::permissions::deny_option_id;
use crate::prompts::PendingPrompt;
use crate::wording;

/// A message on its way.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Sent {
    chat: ChatKey,
    text: String,
    /// The last message of the transcript before it, and the last one that waited.
    after: (u64, u64),
}

/// What a request was for.
#[derive(Debug)]
pub(super) enum Asked {
    /// A new chat, with this model.
    Start {
        model: Option<String>,
    },
    Send(Sent),
    Latest,
    List,
    Archive,
    Restore(String),
    Switch(ChatKey),
    Clis,
    /// The answer to the request with this id.
    Answer(String),
    Other,
}

impl Asked {
    pub(super) const fn holds_message(&self) -> bool {
        matches!(self, Self::Send(_))
    }
}

/// The messages that wait for their turn.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Waiting {
    pub(crate) texts: Vec<String>,
    /// They are not sent until the user says so.
    pub(crate) is_paused: bool,
}

impl Client {
    /// Sends a message now, or as soon as the chat can take it.
    pub(crate) fn send(&mut self, text: String) {
        if self.goal == Goal::Shown && self.current.is_none() {
            self.events.push(Event::Returned(text));
            self.events.push(Event::Notice(String::from(
                "There is no open chat. /new starts one, and /chats opens a saved one.",
            )));
            return;
        }
        self.outbox.push(text);
        self.go_on();
    }

    /// Changes the mode, the model, or the effort. A chat that is not there yet starts with them.
    pub(crate) fn change(&mut self, changes: Vec<SettingChange>) {
        if self.goal != Goal::New {
            self.changes.extend(changes);
        }
        self.go_on();
    }

    pub(crate) fn delegate(&mut self, enabled: bool) {
        self.wishes.delegate = enabled;
        self.act(ChatAction::Delegate { enabled });
        self.go_on();
    }

    /// Reads the usage of the account.
    pub(crate) fn read_usage(&mut self) {
        let only_unknown = false;
        self.act(ChatAction::ReadUsage { only_unknown });
        self.go_on();
    }

    /// Does not go on by itself when the usage limit is over.
    pub(crate) fn cancel_limit_wait(&mut self) {
        self.act(ChatAction::CancelLimitWait);
        self.go_on();
    }

    /// Connects the agent, which tells what it offers.
    pub(crate) fn wake(&mut self) {
        self.wakes = true;
        self.go_on();
    }

    /// Answers a permission request with `option_id`.
    pub(crate) fn answer_permission(&mut self, request: &PermissionRequest, option_id: String) {
        let request_id = request.request_id.clone();
        self.answer(
            &request.request_id,
            ChatAction::AnswerPermission {
                request_id,
                option_id,
            },
        );
    }

    pub(crate) fn answer_plan(&mut self, request_id: &str, accepted: bool) {
        self.answer(
            request_id,
            ChatAction::AnswerPlan {
                request_id: request_id.to_owned(),
                accepted,
                reason: None,
            },
        );
    }

    /// Whether somebody hears the answer to a request.
    pub(crate) fn can_answer(&self) -> bool {
        self.is_loaded()
    }

    fn answer(&mut self, request_id: &str, action: ChatAction) {
        if !self.can_answer() {
            // The question stays: nobody would hear the answer.
            self.events.push(Event::Notice(String::from(
                "There is no connection to the chat manager at the moment. Answer again once it is back.",
            )));
            return;
        }
        self.prompts.note_answer(request_id);
        if let Goal::Opening(chat_id) = &self.goal {
            let command = Command::Chat {
                project: self.place.project.clone(),
                chat_id: chat_id.clone(),
                action,
            };
            self.request(command, Asked::Answer(request_id.to_owned()));
        } else if let Some(number) = self.act(action) {
            self.asked
                .insert(number, Asked::Answer(request_id.to_owned()));
        }
        self.update();
    }

    /// Denies everything the agent asks.
    pub(crate) fn deny_all(&mut self) {
        let open: Vec<_> = self.prompts.all().cloned().collect();
        for prompt in open {
            match prompt {
                PendingPrompt::Permission(request) => {
                    let deny = deny_option_id(&request.options);
                    self.answer_permission(&request, deny);
                }
                PendingPrompt::Plan(plan) => self.answer_plan(&plan.request_id, false),
            }
        }
    }

    /// Denies everything the agent asks, stops it, and forgets messages that were not sent.
    pub(crate) fn cancel(&mut self) {
        self.outbox.clear();
        self.deny_all();
        if self.is_working() || self.chat().is_some_and(|chat| chat.delegation.active > 0) {
            self.act(ChatAction::Stop);
        }
        self.go_on();
    }

    /// The messages that wait, also those nobody heard yet.
    pub(crate) fn waiting(&self) -> Waiting {
        let chat = self.chat();
        let queue = chat.into_iter().flat_map(|chat| {
            let steers = chat.pending_steers.iter();
            steers.chain(chat.prompt_queue.iter())
        });
        let unsure = self.unsure.iter().map(|sent| sent.text.clone());
        let texts = queue.map(|prompt| prompt.text.clone()).chain(unsure);
        Waiting {
            texts: texts.chain(self.outbox.iter().cloned()).collect(),
            is_paused: chat.is_some_and(|chat| chat.queue_paused || !chat.being_sent.is_empty()),
        }
    }

    /// Sends the waiting messages although an earlier version may have sent them, or drops them.
    pub(crate) fn settle_queue(&mut self, send: bool) {
        let being_sent = self.chat().map_or_default(|chat| chat.being_sent.clone());
        for message in being_sent {
            let again = send;
            self.act(ChatAction::SettleSent { message, again });
        }
        if send {
            self.act(ChatAction::ResumeQueue);
        } else {
            self.outbox.clear();
            self.unsure.clear();
            self.act(ChatAction::ClearQueue { keep: None });
        }
        self.go_on();
    }

    /// What waits belongs to the chat that is left.
    pub(super) fn forget_waiting(&mut self) {
        // A late reply must not replace the chat the user chose in the meantime.
        self.asked.retain(|_, asked| {
            !matches!(
                asked,
                Asked::Latest | Asked::Restore(_) | Asked::Start { .. }
            )
        });
        for sent in std::mem::take(&mut self.unsure) {
            self.return_uncertain(sent);
        }
        self.changes.clear();
        self.switch = None;
        self.wakes = false;
        self.return_outbox();
    }

    pub(super) fn return_outbox(&mut self) {
        for text in std::mem::take(&mut self.outbox) {
            self.events.push(Event::Returned(text));
        }
    }

    fn return_uncertain(&mut self, sent: Sent) {
        self.events.push(Event::Notice(String::from(
            "The previous chat may have received this message. Check it before sending again.",
        )));
        self.events.push(Event::Returned(sent.text));
    }

    /// Goes on after the user did something. A connection that was given up is tried again.
    pub(super) fn go_on(&mut self) {
        if self.link == Link::Down {
            self.crashes.forget();
            self.link = Link::Again;
            self.connect();
        }
        // Messages wait for what the agent offers.
        self.wakes |= self.settings.holds_messages();
        self.update();
    }

    /// Says what waited for the chat.
    pub(super) fn flush(&mut self) {
        let Some(chat) = self.chat().filter(|_| self.goal == Goal::Shown) else {
            return;
        };
        // Until Start is confirmed, no message can have reached this chat. Keep
        // it in the outbox so a new manager can start the chat and send it.
        if chat.chat_id.is_empty() {
            return;
        }
        let is_asleep = !chat.hub_connected && !chat.run_state.is_busy();
        if chat.is_read() && !self.unsure.is_empty() {
            let mut seen = BTreeSet::new();
            let lost = self
                .unsure
                .iter()
                .filter(|sent| !arrived(chat, sent, &mut seen));
            let lost: Vec<_> = lost.map(|sent| sent.text.clone()).collect();
            self.unsure.clear();
            self.outbox.splice(0..0, lost);
        }
        for change in std::mem::take(&mut self.changes) {
            if let Some(number) = self.act(change.into()) {
                self.asked.insert(number, Asked::Other);
            }
        }
        // Once per wish: an agent that cannot start is not started again and again.
        if std::mem::take(&mut self.wakes)
            && is_asleep
            && let Some(number) = self.act(ChatAction::Connect)
        {
            self.asked.insert(number, Asked::Other);
        }
        self.flush_switch();
        if self.settings.holds_messages()
            || self.switch.is_some()
            || self.switch_pending()
            || !self.unsure.is_empty()
        {
            return;
        }
        for text in std::mem::take(&mut self.outbox) {
            self.send_now(text);
        }
    }

    fn send_now(&mut self, text: String) {
        let Some(chat) = self.current else {
            self.events.push(Event::Returned(text));
            return;
        };
        let after = self.chat().map_or((0, 0), last_ids);
        let action = ChatAction::Send {
            text: text.clone(),
            attachments: Vec::new(),
            mode: SendMode::Next,
            unasked: self.wishes.unasked,
        };
        if let Some(number) = self.act(action) {
            self.is_unused = false;
            self.interrupted = Interrupted::No;
            self.echoes.push(text.trim().to_owned());
            self.asked
                .insert(number, Asked::Send(Sent { chat, text, after }));
        } else {
            self.events.push(Event::Returned(text));
        }
    }

    /// Takes over the answer to what was `asked`.
    pub(super) fn settle(&mut self, asked: Asked, result: Result<Answer, ChatError>) {
        let is_lost = matches!(result, Err(ChatError::ManagerLost));
        match (asked, result) {
            (Asked::Start { model }, Err(error)) => {
                self.settings.not_started(model);
                self.current = None;
                if is_lost {
                    self.goal = Goal::New;
                    return;
                }
                self.forget_waiting();
                let error = wording::for_terminal(&error.to_string());
                self.events.push(Event::Failed(error));
            }
            (Asked::Send(sent), Err(_)) if is_lost => {
                if self.current == Some(sent.chat) && self.goal == Goal::Shown {
                    self.unsure.push(sent);
                } else {
                    self.return_uncertain(sent);
                }
            }
            (Asked::Send(_), Err(error @ ChatError::NotSaved(_))) => self.refused(&error),
            (Asked::Send(sent), Err(error)) => {
                let echo = sent.text.trim();
                self.echoes.retain(|text| text != echo);
                self.events.push(Event::Returned(sent.text));
                self.refused(&error);
            }
            (Asked::Latest, Ok(Answer::Used(used))) => self.go_on_with(used),
            (Asked::Latest, Err(_)) if is_lost => self.goal = Goal::Latest,
            (Asked::Latest, Err(error)) => {
                self.goal = Goal::Shown;
                self.forget_waiting();
                self.events
                    .push(Event::Failed(wording::for_terminal(&error.to_string())));
            }
            (Asked::List, Ok(Answer::Used(used))) => {
                let entries = self.open_entries(&used);
                self.offer(ChatList::Open, entries);
            }
            (Asked::Archive, Ok(Answer::Titles(titles))) => self.archived(&titles),
            // Whether it is there shows once the chats are known again.
            (Asked::Archive, Err(_)) if is_lost => self.goal = Goal::Shown,
            (Asked::Archive, Err(error)) => {
                self.goal = Goal::Shown;
                self.refused(&error);
            }
            (Asked::Restore(id), Ok(_)) => self.goal = Goal::Open(id),
            (Asked::Restore(id), Err(_)) if is_lost => self.goal = Goal::Open(id),
            (Asked::Restore(_), Err(error)) => {
                self.forget_waiting();
                self.goal = Goal::Shown;
                self.refused(&error);
            }
            (Asked::Switch(chat), _) if Some(chat) != self.current => {}
            (Asked::Switch(_), Err(error)) => {
                // A message meant for the new account must never go to the old one.
                self.return_outbox();
                self.refused(&error);
            }
            (Asked::Switch(_), Ok(answer)) => {
                self.wakes = true;
                if let Answer::Account { label, switched } = answer {
                    self.events.push(Event::Notice(if switched {
                        format!("This chat runs on {label} now.")
                    } else {
                        format!("This chat runs on {label} already.")
                    }));
                }
            }
            (_, Err(ChatError::AlreadyAnswered)) => self.events.push(Event::Notice(String::from(
                "Another program answered this request already.",
            ))),
            (Asked::Answer(id), Err(error)) => {
                self.prompts.forget_answer(&id);
                if !is_lost {
                    self.refused(&error);
                }
            }
            (_, Err(error)) if !is_lost => self.refused(&error),
            _ => {}
        }
    }
}

/// The newest message of the transcript and the newest one that waits.
fn last_ids(chat: &ChatCopy) -> (u64, u64) {
    let last = chat.confirmed_messages().last();
    let queued = chat.prompt_queue.iter().map(|prompt| prompt.id).max();
    (last.map_or(0, |message| message.id), queued.unwrap_or(0))
}

/// Whether the lost manager saved `sent`: it is in the transcript, or it waits.
fn arrived(chat: &ChatCopy, sent: &Sent, seen: &mut BTreeSet<(bool, u64)>) -> bool {
    let text = sent.text.trim();
    // Match in sending order. A single saved line can only confirm one send.
    let messages = chat.confirmed_messages();
    let count = messages
        .iter()
        .rev()
        .take_while(|message| message.id > sent.after.0)
        .count();
    messages.iter().skip(messages.len() - count).any(|message| {
        message.role == ChatMessageRole::User
            && message.text.trim() == text
            && seen.insert((false, message.id))
    }) || chat.prompt_queue.iter().any(|prompt| {
        prompt.id > sent.after.1 && prompt.text.trim() == text && seen.insert((true, prompt.id))
    })
}
