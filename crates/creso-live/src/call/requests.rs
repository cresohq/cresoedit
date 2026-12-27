//! Requests of other agents that wait for the user.

use creso_remote::{LiveAnswer, LiveRequest, LiveServerMessage};

use super::{Action, Call};
use crate::answer::{Answer, parse_answer};

/// The requests that wait, and the one the user is being asked about.
#[derive(Debug, Default)]
pub(super) struct Requests {
    waiting: Vec<Waiting>,
    asking: Option<Asking>,
}

#[derive(Debug)]
struct Waiting {
    request: LiveRequest,
    told: bool,
}

#[derive(Debug)]
struct Asking {
    id: String,
    /// The user was asked a second time.
    again: bool,
}

impl Requests {
    pub(super) fn all(&self) -> Vec<LiveRequest> {
        self.waiting.iter().map(|w| w.request.clone()).collect()
    }

    /// Whether the next thing the user says is an answer.
    pub(super) const fn is_asking(&self) -> bool {
        self.asking.is_some()
    }
}

impl Call {
    /// An agent waits for the user.
    pub(crate) fn add_request(&mut self, request: LiveRequest) {
        let known = self
            .requests
            .waiting
            .iter()
            .any(|w| w.request.id == request.id);
        if !known {
            self.send(LiveServerMessage::Request(Box::new(request.clone())));
            self.requests.waiting.push(Waiting {
                request,
                told: false,
            });
        }
    }

    /// A request was answered somewhere or withdrawn.
    pub(crate) fn request_gone(&mut self, id: &str) {
        self.requests.waiting.retain(|w| w.request.id != id);
        self.requests.asking.take_if(|asking| asking.id == id);
        self.send(LiveServerMessage::RequestDone { id: id.to_owned() });
    }

    /// Asks about `request`, also when the user was already told about it.
    pub(crate) fn ask_about(&mut self, request: LiveRequest) {
        let id = request.id.clone();
        self.add_request(request);
        for waiting in &mut self.requests.waiting {
            if waiting.request.id == id {
                waiting.told = false;
            }
        }
    }

    /// Tells the user about the next request and takes an answer to it when that is allowed.
    /// Returns `false` when there is nothing new or the user still has to answer.
    pub(super) fn ask_next_request(&mut self) -> bool {
        if self.requests.is_asking() {
            return false;
        }
        let Some(next) = self.requests.waiting.iter_mut().find(|w| !w.told) else {
            return false;
        };
        next.told = true;
        let request = next.request.clone();
        if request.answer == LiveAnswer::Voice {
            self.requests.asking = Some(Asking {
                id: request.id.clone(),
                again: false,
            });
        }
        self.host_says(&self.language.request(&request));
        true
    }

    /// Takes `text` as the answer to the open question. Returns what the agent should get
    /// instead when it is none.
    pub(super) fn answer_request(&mut self, text: &str) -> Option<String> {
        let Some(asking) = self.requests.asking.take() else {
            return Some(text.to_owned());
        };
        let request = self
            .requests
            .waiting
            .iter()
            .map(|w| &w.request)
            .find(|request| request.id == asking.id)
            .cloned();
        let Some(request) = request else {
            return Some(text.to_owned());
        };
        let accepted = match parse_answer(text) {
            Answer::Yes => true,
            Answer::No => false,
            Answer::Unclear if asking.again => {
                return Some(format!(
                    "[CresoEdit] The user was asked whether the chat \"{}\" may do this: {}. They \
                     did not answer yes or no, so it still waits. They said:\n{text}",
                    request.chat, request.title
                ));
            }
            Answer::Unclear => {
                self.requests.asking = Some(Asking {
                    again: true,
                    ..asking
                });
                self.host_says(self.language.yes_or_no());
                return None;
            }
        };
        self.actions.push(Action::Answer {
            request: Box::new(request),
            accepted,
        });
        None
    }

    /// The answer to a request was passed on.
    pub(crate) fn request_answered(&mut self, accepted: bool) {
        self.host_says(self.language.answered(accepted));
    }

    /// The answer could not be passed on, because the request changed or may no longer be
    /// answered from the phone.
    pub(crate) fn request_not_answered(&mut self) {
        self.host_says(self.language.not_answered());
    }
}
