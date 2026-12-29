//! Requests of other agents that wait for the user.

use creso_remote::{LiveAnswer, LiveRequest, LiveServerMessage};

use super::{Action, Call};
use crate::answer::{Answer, parse_answer};
use crate::phrases::SpokenAnswers;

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

    /// Whether a question waits for its answer.
    pub(super) const fn is_asking(&self) -> bool {
        self.asking.is_some()
    }

    fn find(&self, id: &str) -> Option<&LiveRequest> {
        let mut all = self.waiting.iter().map(|w| &w.request);
        all.find(|request| request.id == id)
    }

    fn ask_again(&mut self, id: &str) {
        for waiting in &mut self.waiting {
            waiting.told &= waiting.request.id != id;
        }
    }
}

impl Call {
    /// An agent waits for the user.
    pub(crate) fn add_request(&mut self, mut request: LiveRequest) {
        if request.answer == LiveAnswer::Voice && self.language.spoken_answers().is_none() {
            // Nobody can tell a yes from a no for sure.
            request.answer = LiveAnswer::Tap;
        }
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
        self.requests.ask_again(&id);
        self.talk.expect_no_answer();
    }

    /// Forgets that a question was asked whose answer is not there yet.
    pub(super) fn ask_again_later(&mut self) {
        if let Some(asking) = self.requests.asking.take() {
            self.requests.ask_again(&asking.id);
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
        self.send(LiveServerMessage::Asking {
            id: request.id.clone(),
        });
        self.host_says(&self.language.request(&request));
        true
    }

    /// Takes `text` as the answer to the request `answers`, whose question the user heard to
    /// its end. Returns what the agent should get instead when it is no answer.
    pub(super) fn answer_request(&mut self, text: &str, answers: Option<&str>) -> Option<String> {
        let asked = self.requests.asking.take();
        let request = answers
            .and_then(|id| self.requests.find(id))
            .filter(|request| request.answer == LiveAnswer::Voice)
            .cloned();
        let was_again = match (&asked, &request) {
            (Some(asked), Some(request)) if asked.id == request.id => asked.again,
            (Some(asked), _) => {
                // The user cannot answer what they did not hear.
                self.requests.ask_again(&asked.id);
                false
            }
            (None, _) => false,
        };
        let Some(request) = request else {
            let unheard = asked.and_then(|asked| self.requests.find(&asked.id));
            return Some(unheard.map_or_else(
                || text.to_owned(),
                |request| {
                    format!(
                        "{text}\n\n[CresoEdit] The user has not heard the whole question about \
                         the chat \"{}\" yet, so nothing was allowed or rejected, and you cannot do \
                         it for them. CresoEdit asks again right after your reply.",
                        request.chat
                    )
                },
            ));
        };
        let accepted = match parse_answer(text, self.language) {
            Answer::Yes => true,
            Answer::No => false,
            Answer::Unclear if was_again => {
                return Some(format!(
                    "[CresoEdit] The user was asked whether the chat \"{}\" may do this: {}. They \
                     did not answer yes or no, so it still waits. They said:\n{text}",
                    request.chat, request.title
                ));
            }
            Answer::Unclear => {
                self.requests.asking = Some(Asking {
                    id: request.id.clone(),
                    again: true,
                });
                self.send(LiveServerMessage::Asking { id: request.id });
                self.host_says_about_answers(|answers| answers.yes_or_no);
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
        self.host_says_about_answers(|answers| {
            if accepted {
                answers.allowed
            } else {
                answers.rejected
            }
        });
    }

    /// The answer could not be passed on, because the request changed or may no longer be
    /// answered from the phone.
    pub(crate) fn request_not_answered(&mut self) {
        self.host_says_about_answers(|answers| answers.too_late);
    }

    /// Says something that only comes up where requests are answered by voice.
    fn host_says_about_answers(&mut self, phrase: impl Fn(&SpokenAnswers) -> &'static str) {
        if let Some(answers) = self.language.spoken_answers() {
            self.host_says(&[phrase(answers)]);
        }
    }
}
