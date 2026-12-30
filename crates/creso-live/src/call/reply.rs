//! The reply of the agent: which parts of it are spoken, and when.
//!
//! The first text of a turn is spoken while it is written. After a tool, nobody knows yet whether
//! a text is the result or only a note before the next tool. So it waits for the end of the turn,
//! which is where the result is, and notes in between are only spoken after a long silence.

use std::time::{Duration, Instant};

use creso_remote::LiveSpeaker;

use super::Call;
use crate::chat::Activity;
use crate::phrases::Language;
use crate::script::spoken_length;
use crate::speakable::{Piece, Speakable};

/// A longer text after a tool, as a [`spoken_length`], is more than a note: it is spoken at once.
const LONGEST_NOTE: usize = 240;
/// Silence after which a note before the next tool is worth hearing.
const QUIET_BEFORE_NOTE: Duration = Duration::from_secs(12);
/// What is spoken of one text, as a [`spoken_length`]. The rest is for reading.
const LONGEST_PASSAGE: usize = 900;

/// What happens with a text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Speaks {
    /// It is spoken while it is written.
    Now,
    /// It may be a note before the next tool.
    Later,
    /// The user wanted quiet, or it is long enough.
    NoMore,
}

/// The text between two tools.
#[derive(Debug)]
struct Section {
    /// Its number for the voice.
    passage: u32,
    speaks: Speaks,
    splitter: Speakable,
    text: String,
    /// Its line in the transcript, once it has text.
    line: Option<u32>,
    said: usize,
    told_code: bool,
    told_table: bool,
}

impl Section {
    const fn new(language: Language, passage: u32, speaks: Speaks) -> Self {
        Self {
            passage,
            speaks,
            splitter: Speakable::new(language.phrases().link),
            text: String::new(),
            line: None,
            said: 0,
            told_code: false,
            told_table: false,
        }
    }

    fn is_empty(&self) -> bool {
        self.text.trim().is_empty()
    }
}

/// The turn of the agent.
#[derive(Debug)]
pub(super) struct Reply {
    section: Section,
    /// The last note that was not spoken.
    note: Option<Section>,
    activity: Activity,
}

impl Reply {
    pub(super) const fn new(language: Language, passage: u32) -> Self {
        Self {
            section: Section::new(language, passage, Speaks::Now),
            note: None,
            activity: Activity::Other,
        }
    }

    /// A turn whose beginning the call has not seen.
    pub(super) const fn already_running(language: Language, passage: u32) -> Self {
        let mut reply = Self::new(language, passage);
        reply.section.speaks = Speaks::Later;
        reply
    }

    pub(super) const fn activity(&self) -> Activity {
        self.activity
    }

    /// The voice was stopped in `passage`: the user wants to hear no more of it.
    pub(super) fn stop_speaking(&mut self, passage: Option<u32>) {
        if passage == Some(self.section.passage) {
            self.section.speaks = Speaks::NoMore;
        }
    }
}

/// Whether `delta` begins a second message: some agents send two of them in a row without any
/// space between them.
fn starts_new_message(text: &str, delta: &str) -> bool {
    let Some(before) = text.strip_suffix(['.', '!', '?']) else {
        return false;
    };
    // Not inside an abbreviation or a name such as "z.B." and "Node.JS".
    let word = before.chars().rev().take_while(|ch| ch.is_lowercase());
    word.count() >= 4 && delta.starts_with(char::is_uppercase)
}

impl Call {
    /// The agent starts a turn. What is being said before it goes on.
    pub(super) fn begin_reply(&mut self, now: Instant) {
        self.reply = Reply::new(self.language, self.talk.next_passage());
        self.talk.work_begins(now);
    }

    /// The agent wrote more.
    pub(super) fn reply_text(&mut self, delta: &str) {
        let section = &mut self.reply.section;
        let delta = if section.text.is_empty() || section.text.ends_with("\n\n") {
            delta.trim_start_matches('\n')
        } else {
            delta
        };
        if section.splitter.is_in_text() && starts_new_message(&section.text, delta) {
            section.text.push_str("\n\n");
            let pieces = section.splitter.finish();
            self.say_pieces(pieces);
        }
        let section = &mut self.reply.section;
        section.text.push_str(delta);
        match section.speaks {
            Speaks::Now => {
                let pieces = section.splitter.push(delta);
                self.say_pieces(pieces);
            }
            Speaks::Later if spoken_length(&section.text) > LONGEST_NOTE => {
                section.speaks = Speaks::Now;
                let text = section.text.clone();
                let pieces = section.splitter.push(&text);
                self.say_pieces(pieces);
            }
            Speaks::Later | Speaks::NoMore => {}
        }
        self.show_reply();
    }

    /// The agent does something before it goes on writing.
    pub(super) fn reply_tool(&mut self, activity: Activity, now: Instant) {
        self.reply.activity = activity;
        if !self.reply.section.is_empty() {
            if self.reply.section.speaks != Speaks::Later
                || (self.can_speak() && self.talk.is_silent_for(QUIET_BEFORE_NOTE, now))
            {
                self.finish_section();
                self.reply.note = None;
            }
            self.show_reply();
        }
        let section = Section::new(self.language, self.talk.next_passage(), Speaks::Later);
        let before = std::mem::replace(&mut self.reply.section, section);
        if !before.is_empty() && before.speaks == Speaks::Later {
            self.reply.note = Some(before);
        }
    }

    /// Says what is left of the text.
    fn finish_section(&mut self) {
        let section = &mut self.reply.section;
        let pieces = match std::mem::replace(&mut section.speaks, Speaks::Now) {
            Speaks::Now => section.splitter.finish(),
            Speaks::Later => {
                let text = section.text.clone();
                let mut pieces = section.splitter.push(&text);
                pieces.extend(section.splitter.finish());
                pieces
            }
            Speaks::NoMore => {
                section.speaks = Speaks::NoMore;
                return;
            }
        };
        self.say_pieces(pieces);
    }

    /// Says the result: the text after the last tool, or else the last note.
    pub(super) fn finish_reply(&mut self) -> bool {
        self.show_reply();
        if self.reply.section.is_empty()
            && let Some(note) = self.reply.note.take()
        {
            self.reply.section = note;
        }
        let has_result = !self.reply.section.is_empty();
        self.finish_section();
        has_result
    }

    /// The agent ended its turn.
    pub(super) fn end_reply(&mut self, error: Option<String>) {
        if std::mem::take(&mut self.stopping) {
            self.show_reply();
            self.host_says(&[self.language.phrases().stopped]);
        } else {
            let has_result = self.finish_reply();
            if let Some(error) = error {
                self.tell_failure(&error);
            } else if !has_result {
                self.host_says(&[self.language.phrases().finished]);
            }
        }
        // Text that arrives later belongs to no turn, but is not lost.
        self.reply = Reply::new(self.language, self.talk.next_passage());
    }

    fn say_pieces(&mut self, pieces: Vec<Piece>) {
        let phrases = self.language.phrases();
        for piece in pieces {
            let section = &mut self.reply.section;
            if section.speaks == Speaks::NoMore {
                return;
            }
            let (text, joins) = match piece {
                Piece::Say(_) if section.said > LONGEST_PASSAGE => {
                    section.speaks = Speaks::NoMore;
                    (phrases.rest.to_owned(), false)
                }
                Piece::Say(text) => {
                    section.said += spoken_length(&text);
                    (text, true)
                }
                Piece::Code if !std::mem::replace(&mut section.told_code, true) => {
                    (phrases.code.to_owned(), false)
                }
                Piece::Table if !std::mem::replace(&mut section.told_table, true) => {
                    (phrases.table.to_owned(), false)
                }
                Piece::Code | Piece::Table => continue,
            };
            let passage = section.passage;
            self.speak(text, joins, passage);
        }
    }

    /// Updates the line of the text in the transcript.
    fn show_reply(&mut self) {
        let section = &mut self.reply.section;
        let text = section.text.trim();
        if text.is_empty() {
            return;
        }
        if let Some(id) = section.line {
            if let Some(line) = self.transcript.change(id, text) {
                self.send_line(&line);
            }
        } else {
            let text = text.to_owned();
            self.reply.section.line = Some(self.add_line(LiveSpeaker::Agent, text));
        }
    }
}
