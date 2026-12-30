//! Requests of the agent that wait for the user.

use creso_remote::{LiveAnswer, LiveRequest, LiveServerMessage};

use super::{Action, Call};
use crate::answer::{Answer, parse_answer};
use crate::phrases::SpokenAnswers;
use crate::script::spoken_length;

/// A longer text, as a [`spoken_length`], is no yes or no in any language.
const LONGEST_ANSWER: usize = 16;

/// What the user meant with what they said.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Said {
    /// An answer to a request, which was dealt with.
    Answer,
    /// A message to the agent.
    Message(String),
}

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

    pub(super) const fn is_empty(&self) -> bool {
        self.waiting.is_empty()
    }

    /// Whether a plan waits. A message rejects it and tells why.
    pub(super) fn has_plan(&self) -> bool {
        self.waiting.iter().any(|w| w.request.plan)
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
    /// The agent waits for the user.
    pub(super) fn add_request(&mut self, mut request: LiveRequest) {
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
    pub(super) fn request_gone(&mut self, id: &str) {
        self.requests.waiting.retain(|w| w.request.id != id);
        self.requests.asking.take_if(|asking| asking.id == id);
        self.send(LiveServerMessage::RequestDone { id: id.to_owned() });
    }

    /// Forgets that a question was asked whose answer is not there yet.
    pub(super) fn ask_again_later(&mut self) {
        if let Some(asking) = self.requests.asking.take() {
            self.requests.ask_again(&asking.id);
        }
    }

    /// Tells the user about the next request and takes an answer to it when that is allowed.
    pub(super) fn ask_next_request(&mut self) {
        if self.requests.is_asking() {
            return;
        }
        let Some(next) = self.requests.waiting.iter_mut().find(|w| !w.told) else {
            return;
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
    }

    /// Takes `text` as the answer to the request `answers`, whose question the user heard to
    /// its end.
    pub(super) fn answer_request(&mut self, text: &str, answers: Option<&str>) -> Said {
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
            // A delayed answer to a vanished question must not turn into a chat prompt.
            if let Some(id) = answers
                && self.requests.find(id).is_none()
                && parse_answer(text, self.language) != Answer::Unclear
            {
                self.request_not_answered();
                return Said::Answer;
            }
            return self.answer_unasked(text);
        };
        let accepted = match parse_answer(text, self.language) {
            Answer::Yes => true,
            Answer::No => false,
            // It says something else. The agent gets it, and the request still waits.
            Answer::Unclear if was_again => return Said::Message(text.to_owned()),
            Answer::Unclear => {
                self.requests.asking = Some(Asking {
                    id: request.id.clone(),
                    again: true,
                });
                self.send(LiveServerMessage::Asking { id: request.id });
                self.host_says_about_answers(|answers| answers.yes_or_no);
                return Said::Answer;
            }
        };
        self.actions.push(Action::Answer {
            request: Box::new(request),
            accepted,
        });
        Said::Answer
    }

    /// Decides about `text`, which answers no question the user has heard. While something waits,
    /// a yes or no is not for the agent: as a message it would reject a plan.
    fn answer_unasked(&mut self, text: &str) -> Said {
        let is_answer = if self.language.spoken_answers().is_some() {
            parse_answer(text, self.language) != Answer::Unclear
        } else {
            spoken_length(text) <= LONGEST_ANSWER
        };
        // Even a remark would reject a pending plan if sent as a chat message.
        let waiting =
            self.requests.waiting.first_mut().filter(|w| {
                is_answer || (w.request.plan && w.request.answer == LiveAnswer::Computer)
            });
        let Some(waiting) = waiting else {
            return Said::Message(text.to_owned());
        };
        let phrases = self.language.phrases();
        let hint = match waiting.request.answer {
            LiveAnswer::Voice => {
                waiting.told = false;
                return Said::Answer;
            }
            LiveAnswer::Tap => phrases.needs_tap,
            LiveAnswer::Computer => phrases.needs_computer,
        };
        self.host_says(&[hint]);
        Said::Answer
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
