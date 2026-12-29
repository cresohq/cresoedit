//! What the user said while the computer still writes it down. The phone's text stands in for it.

use std::time::{Duration, Instant};

use creso_remote::LiveSpeaker;

use super::Call;
use crate::answer::{Answer, parse_answer};

/// A sentence that is being written down.
#[derive(Debug)]
pub(super) struct Understanding {
    /// Its line in the transcript, which shows the phone's text for now.
    line: u32,
    draft: String,
    /// The request it answers.
    answers: Option<String>,
    until: Instant,
}

impl Call {
    /// The user said something the phone understood as `draft`. The better text comes with
    /// [`Self::understood`] for the returned line, within `limit`. Other than that it is like
    /// [`Self::user_said`].
    pub(crate) fn user_spoke(
        &mut self,
        draft: &str,
        answers: Option<String>,
        limit: Duration,
        now: Instant,
    ) -> u32 {
        self.settle(now);
        self.hearing = None;
        // Right away: the phone repeats a sentence whose turn has not begun after a lost connection.
        self.take_turn(now);
        self.paused = None;
        let draft = draft.trim().to_owned();
        let line = self.add_line(LiveSpeaker::You, draft.clone());
        self.understanding = Some(Understanding {
            line,
            draft,
            answers,
            until: now + limit,
        });
        self.show_state(now);
        line
    }

    /// The sentence of `line` was written down as `text`, or could not be.
    pub(crate) fn understood(&mut self, line: u32, text: Option<&str>, now: Instant) {
        if let Some(spoken) = self.understanding.take_if(|spoken| spoken.line == line) {
            self.take_words(&spoken, text, now);
        }
    }

    /// Goes on with the phone's text for a sentence that is still being written down.
    pub(super) fn settle(&mut self, now: Instant) {
        if let Some(spoken) = self.understanding.take() {
            self.take_words(&spoken, None, now);
        }
    }

    /// Like [`Self::settle`], once the sentence took too long.
    pub(super) fn stop_waiting_for_words(&mut self, now: Instant) {
        if self
            .understanding
            .as_ref()
            .is_some_and(|spoken| now >= spoken.until)
        {
            self.settle(now);
        }
    }

    fn take_words(&mut self, spoken: &Understanding, text: Option<&str>, now: Instant) {
        let answers = spoken.answers.as_deref();
        let draft = spoken.draft.as_str();
        let text = text.map(str::trim).filter(|text| !text.is_empty());
        let text = text.unwrap_or(draft);
        if text != draft
            && let Some(line) = self.transcript.change(spoken.line, text)
        {
            self.send_line(&line);
        }
        let is_contradiction = matches!(
            (
                parse_answer(draft, self.language),
                parse_answer(text, self.language)
            ),
            (Answer::Yes, Answer::No) | (Answer::No, Answer::Yes)
        );
        if answers.is_some() && is_contradiction {
            // Neither may decide about a permission, so the user is asked again.
            self.reply_to(&format!("{draft} / {text}"), answers, now);
        } else {
            self.reply_to(text, answers, now);
        }
    }
}
