//! Which chat is shown: a new one, the last one of the project, or one of the list.

use std::time::{Duration, SystemTime};

use creso_agents::ProviderId;
use creso_chats_client::copy::{ChatCopy, ChatKey};
use creso_chats_client::protocol::{ChatAction, Command, StartChat};
use creso_ssh::path::plain;

use super::feed::Feed;
use super::sending::Asked;
use super::{Client, Event, Interrupted};
use crate::wording;

/// The chat to show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Goal {
    /// A new one.
    New,
    /// The one of the project that was used last.
    Latest,
    /// The manager looks for the last one.
    Asking,
    /// The one with this id.
    Open(String),
    /// The one with this id leaves the archive.
    Opening(String),
    /// The chat that is shown goes into the archive.
    Archiving,
    /// It is shown.
    Shown,
}

/// Another agent or account for the chat.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Switch {
    Provider(ProviderId),
    Account(String),
}

/// Which saved chats to choose from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ChatList {
    Open,
    Archived,
}

/// A saved chat to choose.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ChatEntry {
    pub(crate) id: String,
    pub(crate) title: String,
    pub(crate) provider: ProviderId,
    /// How long ago it was used, when known.
    pub(crate) age: Option<Duration>,
    pub(crate) is_working: bool,
    pub(crate) is_current: bool,
}

impl Client {
    /// Goes on towards the chat to show, now that the chats of the project are known.
    pub(super) fn choose(&mut self) {
        if let Some(error) = self
            .project()
            .and_then(|project| project.load_error.clone())
            && self.goal != Goal::Shown
        {
            self.goal = Goal::Shown;
            self.events.push(Event::Failed(wording::not_loaded(&error)));
            return;
        }
        match self.goal.clone() {
            Goal::New => self.start(),
            Goal::Latest => {
                self.goal = Goal::Asking;
                let project = self.place.project.clone();
                self.request(Command::LastUsed { project }, Asked::Latest);
            }
            Goal::Open(id) => self.open_now(id),
            Goal::Shown if self.current.is_some() && self.chat().is_none() => {
                self.current = None;
                if self.is_unused {
                    // Nobody keeps an empty chat.
                    self.start();
                } else {
                    self.forget_waiting();
                    self.events.push(Event::Error(GONE.to_owned()));
                }
            }
            Goal::Shown | Goal::Asking | Goal::Opening(_) | Goal::Archiving => {}
        }
    }

    fn start(&mut self) {
        let provider = self.settings.provider();
        let (model, mut own) = self.settings.start();
        own.folder = self.place.own_folder();
        own.delegates = self.wishes.delegate.then_some(true);
        let chat = StartChat {
            profile_id: self.wishes.profile_id.clone(),
            model: model.clone(),
            own,
            ..StartChat::new(provider)
        };
        let project = self.place.project.clone();
        let title = provider.display_name().to_owned();
        match self.copy.start(project, chat, title) {
            Ok((key, number)) => {
                self.asked.insert(number, Asked::Start { model });
                self.changes.clear();
                self.show(key, None);
                self.is_unused = true;
            }
            Err(error) => {
                self.goal = Goal::Shown;
                self.refused(&error);
            }
        }
    }

    fn open_now(&mut self, id: String) {
        let project = self.place.project.clone();
        let Some(known) = self.project() else {
            return;
        };
        if let Some(chat) = known.chat_by_id(&id) {
            let (key, title, provider) = (chat.chat_key, chat.title.clone(), chat.provider);
            if self.is_first {
                let refused = self.settings.adopt(provider);
                self.events.extend(refused.map(Event::Notice));
            } else {
                self.archive_unused();
                self.settings.show(provider);
            }
            let delegates = self.is_first && self.wishes.delegate;
            self.show(key, Some(title));
            if delegates {
                self.act(ChatAction::Delegate { enabled: true });
            }
            self.wakes = true;
        } else if known.archived_chat(&id).is_some() {
            self.goal = Goal::Opening(id.clone());
            let command = Command::Restore {
                project,
                chat_id: id.clone(),
            };
            self.request(command, Asked::Restore(id));
        } else {
            self.forget_waiting();
            self.goal = Goal::Shown;
            self.events.push(Event::Error(String::from(
                "This chat is not there any more.",
            )));
        }
    }

    /// Shows the chat `key` from now on.
    fn show(&mut self, key: ChatKey, opened: Option<String>) {
        self.goal = Goal::Shown;
        self.current = Some(key);
        self.is_first = false;
        self.is_unused = false;
        self.feed = Feed::default();
        self.was_read = false;
        self.was_connected = false;
        self.was_busy = false;
        self.last_error = None;
        self.allowed = None;
        self.echoes.clear();
        self.interrupted = Interrupted::No;
        let replaces = std::mem::take(&mut self.replaces);
        self.events.push(Event::Chat { opened, replaces });
    }

    /// Lets go of the chat that is shown if nobody wrote in it.
    pub(super) fn archive_unused(&mut self) {
        let chat = self.chat().filter(|_| self.is_unused);
        let Some(chat) = chat.filter(|chat| !chat.chat_id.is_empty() && chat.is_unused()) else {
            return;
        };
        let command = Command::Archive {
            project: self.place.project.clone(),
            chats: vec![chat.chat_id.clone()],
            unused_only: true,
        };
        self.request(command, Asked::Other);
    }

    /// Moves the chat that is shown into the archive. Another one follows once it is there.
    pub(crate) fn archive_chat(&mut self) {
        let chat = self.chat().filter(|_| self.goal == Goal::Shown);
        let refusal = match chat {
            None => Some("There is no open chat to archive."),
            Some(chat) if self.is_unused || chat.chat_id.is_empty() => {
                Some("Nobody wrote in this chat yet, so there is nothing to archive.")
            }
            Some(chat) if self.is_working() || !chat.prompt_queue.is_empty() => Some(
                "The agent still works or messages wait. Stop it with Esc, or drop them with \
                 /queue clear, then archive the chat.",
            ),
            Some(_) => None,
        };
        if let Some(refusal) = refusal {
            self.events.push(Event::Notice(refusal.to_owned()));
            return;
        }
        let Some(chat) = chat else {
            return;
        };
        let (id, profile_id) = (chat.chat_id.clone(), chat.profile_id.clone());
        self.wishes.profile_id = profile_id;
        self.goal = Goal::Archiving;
        let command = Command::Archive {
            project: self.place.project.clone(),
            chats: vec![id],
            unused_only: false,
        };
        self.request(command, Asked::Archive);
        self.say();
    }

    /// The chat is in the archive if `titles` has it.
    pub(super) fn archived(&mut self, titles: &[String]) {
        let Some(title) = titles.first() else {
            self.goal = Goal::Shown;
            self.events.push(Event::Error(String::from(
                "The chat could not be archived. Try again in a moment.",
            )));
            return;
        };
        self.forget_waiting();
        self.replaces = true;
        self.goal = Goal::New;
        self.events.push(Event::Notice(format!(
            "Archived: {title}. /archived opens it again."
        )));
    }

    /// Starts another chat with the settings of this one.
    pub(crate) fn new_chat(&mut self) {
        self.wishes.profile_id = self.chat().and_then(|chat| chat.profile_id.clone());
        self.archive_unused();
        self.forget_waiting();
        self.replaces = true;
        self.goal = Goal::New;
        self.go_on();
    }

    /// Opens the chat `id`, from the archive too.
    pub(crate) fn open_chat(&mut self, id: String) {
        if self.chat().is_some_and(|chat| chat.chat_id == id) {
            return;
        }
        self.forget_waiting();
        self.replaces = true;
        self.goal = Goal::Open(id);
        self.go_on();
    }

    /// Asks for the chats of `list`, which come as [`Event::Chats`].
    pub(crate) fn list_chats(&mut self, list: ChatList) {
        if !self.is_loaded() {
            self.events.push(Event::Notice(String::from(
                "The chats are still being loaded. Try again in a moment.",
            )));
            return;
        }
        match list {
            ChatList::Open => {
                let project = self.place.project.clone();
                self.request(Command::LastUsed { project }, Asked::List);
                self.say();
            }
            // The archive knows by itself when its chats were used.
            ChatList::Archived => self.offer(list, self.archived_entries()),
        }
    }

    /// The chat that was used last, or a new one when there is none.
    pub(super) fn go_on_with(&mut self, used: Vec<(String, u64)>) {
        self.goal = if let Some(id) = latest(used) {
            Goal::Open(id)
        } else {
            self.events.push(Event::Notice(format!(
                "{} has no chat to go on with. This is a new one.",
                plain(&self.place.project)
            )));
            Goal::New
        };
    }

    /// Shows the chats of `list`, or says that there are none and where the others are.
    pub(super) fn offer(&mut self, list: ChatList, chats: Vec<ChatEntry>) {
        let event = if !chats.is_empty() {
            Event::Chats(list, chats)
        } else if list == ChatList::Archived {
            Event::Notice(String::from("This project has no archived chats."))
        } else if self.archived_entries().is_empty() {
            Event::Notice(String::from("This project has no saved chats yet."))
        } else {
            Event::Notice(String::from(
                "This project has no open chats. /archived shows the archived ones.",
            ))
        };
        self.events.push(event);
    }

    /// The open chats, the last used first.
    pub(super) fn open_entries(&self, used: &[(String, u64)]) -> Vec<ChatEntry> {
        let Some(project) = self.project() else {
            return Vec::new();
        };
        let age = ages();
        let used = |chat: &ChatCopy| used.iter().find(|(id, _)| *id == chat.chat_id);
        let open = project.visible_chats(&self.profiles).filter_map(|chat| {
            let is_current = self.current == Some(chat.chat_key);
            let at = used(chat);
            let is_shown = !chat.ephemeral && (at.is_some() || is_current || !chat.is_unused());
            is_shown.then(|| ChatEntry {
                id: chat.chat_id.clone(),
                title: chat.title.clone(),
                provider: chat.provider,
                age: at.map(|(_, at)| age(*at)),
                is_working: chat.run_state.is_busy() && !chat.is_unused(),
                is_current,
            })
        });
        let mut entries: Vec<_> = open.collect();
        entries.sort_by_key(|entry| entry.age);
        entries
    }

    /// The archived chats, the last used first.
    fn archived_entries(&self) -> Vec<ChatEntry> {
        let Some(project) = self.project() else {
            return Vec::new();
        };
        let age = ages();
        let archived = project.visible_archived_chats(&self.profiles);
        let archived = archived.map(|chat| ChatEntry {
            id: chat.id.clone(),
            title: chat.title.clone(),
            provider: chat.provider,
            age: Some(age(chat.updated_at_secs)),
            is_working: false,
            is_current: false,
        });
        let mut entries: Vec<_> = archived.collect();
        entries.sort_by_key(|entry| entry.age);
        entries
    }

    /// Switches the agent or the account of the chat, once its answer ended.
    pub(crate) fn switch(&mut self, switch: Switch) {
        if self.is_working() {
            self.events.push(Event::Notice(String::from(
                "Switching once the current answer ends (Esc stops it).",
            )));
        }
        self.switch = Some(switch);
        self.go_on();
    }

    /// Switches as soon as nothing works, and the CLI to switch to was looked for.
    pub(super) fn flush_switch(&mut self) {
        let Some(chat) = self.current else {
            return;
        };
        if self.is_working() || self.switch_pending() {
            return;
        }
        let action = match self.switch.take() {
            Some(Switch::Provider(provider)) => {
                let clis = self.copy.accounts().clis();
                if clis.is_pending(provider) && !clis.is_installed(provider) {
                    if !clis.probing && !self.asked.values().any(|a| matches!(a, Asked::Clis)) {
                        self.request(Command::DetectClis { all: false }, Asked::Clis);
                    }
                    self.switch = Some(Switch::Provider(provider));
                    return;
                }
                ChatAction::SwitchProvider { provider }
            }
            Some(Switch::Account(profile_id)) => ChatAction::SwitchAccount { profile_id },
            None => return,
        };
        if let Some(number) = self.act(action) {
            self.asked.insert(number, Asked::Switch(chat));
        } else {
            self.return_outbox();
        }
    }

    pub(super) fn switch_pending(&self) -> bool {
        self.asked
            .values()
            .any(|asked| matches!(asked, Asked::Switch(chat) if Some(*chat) == self.current))
    }
}

const GONE: &str = "This chat was closed in another program. /archived opens it again, and /new \
starts another one.";

/// Tells how long ago a time in seconds since 1970 was.
fn ages() -> impl Fn(u64) -> Duration {
    let now = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default();
    move |at| now.saturating_sub(Duration::from_secs(at))
}

/// The chat with the newest time. Of several, the one that was opened last.
fn latest(used: Vec<(String, u64)>) -> Option<String> {
    let newest = used.into_iter().max_by_key(|(_, at)| *at);
    newest.map(|(id, _)| id)
}

#[cfg(test)]
mod tests {
    use super::latest;

    #[test]
    fn continue_goes_on_with_the_chat_used_last() {
        let used = |chats: &[(&str, u64)]| {
            let chats = chats.iter().map(|(id, at)| ((*id).to_owned(), *at));
            latest(chats.collect())
        };
        assert_eq!(used(&[("a", 5), ("b", 9), ("c", 7)]).as_deref(), Some("b"));
        assert_eq!(used(&[("a", 5), ("b", 5)]).as_deref(), Some("b"));
        assert_eq!(used(&[]), None);
    }
}
