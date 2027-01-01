//! Reads one reply of a chat aloud with the voice of Live.
//!
//! Only one reply is read at a time, on whatever device: starting another one ends it, and so
//! does a call. The text is spoken in passages of a few sentences and only a little ahead of what is
//! heard, so stopping early wastes no work.

mod progress;
#[cfg(test)]
mod tests;

pub use progress::PlaybackProgress;

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use creso_speech::VoiceModelFiles;
use tracing::{debug, warn};

use crate::phrases::Language;
use crate::script::spoken_length;
use crate::session::LiveCalls;
use crate::speakable::{Piece, pieces_of};
use crate::spoken_language::language_of;
use crate::voice::{Passage, Speech, VoiceClient, VoiceError, VoiceUse};

/// Sound made ahead of what is heard.
const AHEAD: Duration = Duration::from_secs(15);
/// Longest wait between two looks whether the listener is still there.
const LOOK: Duration = Duration::from_millis(250);

/// Samples per second of the sound a [`Listener`] gets.
pub const SAMPLE_RATE: u32 = 24_000;

/// How reading a reply ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadingEnd {
    /// Everything was read.
    Done,
    /// Somebody stopped it, or something else is read or said now.
    Stopped,
    /// A Live call needs the voice.
    InCall,
    /// There is nothing to read, only code or tables.
    NothingToSay,
    /// The computer makes sound more slowly than it plays.
    TooSlow,
    /// The voice or the sound does not work.
    Failed(String),
}

/// Gets the sound of a reply, on a thread of its own.
pub trait Listener: Send {
    /// Whether somebody still listens.
    fn is_wanted(&self) -> bool {
        true
    }

    /// Called just before sending the sound of a passage starting at `sentence` (0-based),
    /// with the relative spoken length of each sentence in that passage, and how fast it is
    /// spoken in percent.
    fn at(&mut self, _sentence: usize, _weights: &[usize], _tempo: u16) {}

    /// Plays more sound: [`SAMPLE_RATE`], 16-bit little-endian, mono.
    ///
    /// # Errors
    /// Returns why it cannot be played, which ends the reading.
    fn sound(&mut self, pcm: Vec<u8>) -> Result<(), String>;

    /// Called once, at last.
    fn ended(self: Box<Self>, end: ReadingEnd);
}

/// A reply that is being read. Dropping `_stop` stops it.
#[derive(Debug)]
struct Reading {
    id: u64,
    _stop: Sender<()>,
}

#[derive(Debug, Default)]
struct Current {
    reading: Option<Reading>,
    last_id: u64,
}

/// The one reply that can be read at a time.
#[derive(Debug, Default)]
pub(crate) struct Reader(Arc<Mutex<Current>>);

impl Reader {
    fn lock(&self) -> std::sync::MutexGuard<'_, Current> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn is_reading(&self) -> bool {
        self.lock().reading.is_some()
    }

    /// Stops whatever is read.
    pub(crate) fn stop(&self) {
        self.lock().reading = None;
    }

    fn stop_one(&self, id: u64) {
        self.lock().reading.take_if(|reading| reading.id == id);
    }

    /// Reads `text` to `listener` as `speaker`, starting at sentence `from` (0-based), with the
    /// voice that `start` gets ready, instead of what is read now. Does not block.
    pub(crate) fn start(
        &self,
        (text, speaker): (&str, &'static str),
        from: usize,
        start: impl FnOnce() -> Result<VoiceClient, VoiceError> + Send + 'static,
        mut listener: Box<dyn Listener>,
    ) {
        let (sentences, language) = sentences_of(text);
        if sentences.is_empty() {
            return listener.ended(ReadingEnd::NothingToSay);
        }
        if from >= sentences.len() {
            return listener.ended(ReadingEnd::Done);
        }
        let (stop, stopped) = channel();
        let id = {
            let mut current = self.lock();
            current.last_id += 1;
            let id = current.last_id;
            current.reading = Some(Reading { id, _stop: stop });
            id
        };
        let current = Self(Arc::clone(&self.0));
        let spawned = thread::Builder::new()
            .name(String::from("creso-read-aloud"))
            .spawn(move || {
                let end = match start() {
                    Ok(client) => {
                        let mut speech = Speech::new(&client, speaker);
                        read(
                            &mut speech,
                            (&sentences, language),
                            from,
                            &stopped,
                            listener.as_mut(),
                        )
                    }
                    Err(err) => end_of(&err),
                };
                debug!(?end, "Reading a reply aloud ended");
                current.stop_one(id);
                listener.ended(end);
            });
        if let Err(err) = spawned {
            warn!(%err, "Could not read a reply aloud");
            self.stop_one(id);
        }
    }
}

impl LiveCalls {
    /// Reads the Markdown `text` of a reply to `listener`, instead of what is read now. Does not
    /// block. It ends early when [`Listener::is_wanted`] says so.
    pub fn read_aloud(
        &self,
        text: &str,
        program: PathBuf,
        files: VoiceModelFiles,
        listener: Box<dyn Listener>,
    ) {
        self.read_aloud_from(text, 0, program, files, listener);
    }

    /// Like [`Self::read_aloud`], starting from sentence `from` (0-based).
    pub fn read_aloud_from(
        &self,
        text: &str,
        from: usize,
        program: PathBuf,
        files: VoiceModelFiles,
        listener: Box<dyn Listener>,
    ) {
        if self.is_busy() {
            return listener.ended(ReadingEnd::InCall);
        }
        // Held by the reading's thread until it ends.
        let used = Arc::new(self.engine.hold());
        let voice = Arc::clone(&used);
        self.reader.start(
            (text, self.voice()),
            from,
            move || voice.start(&program, &files),
            Box::new(Holding { listener, used }),
        );
        // A call that started meanwhile did not see this reading.
        if self.is_busy() {
            self.reader.stop();
        }
    }
}

/// Keeps the voice loaded while somebody listens.
struct Holding {
    listener: Box<dyn Listener>,
    used: Arc<VoiceUse>,
}

impl Listener for Holding {
    fn is_wanted(&self) -> bool {
        self.listener.is_wanted()
    }

    fn at(&mut self, sentence: usize, weights: &[usize], tempo: u16) {
        self.listener.at(sentence, weights, tempo);
    }

    fn sound(&mut self, pcm: Vec<u8>) -> Result<(), String> {
        self.listener.sound(pcm)
    }

    fn ended(self: Box<Self>, end: ReadingEnd) {
        let Self { listener, used } = *self;
        if end == ReadingEnd::TooSlow {
            used.give_up();
        }
        drop(used);
        listener.ended(end);
    }
}

/// What is read of `text`, and its language if that is clear.
fn sentences_of(text: &str) -> (Vec<String>, Option<Language>) {
    let say = |link| -> Vec<String> {
        pieces_of(text, link)
            .into_iter()
            .filter_map(|piece| match piece {
                Piece::Say(sentence) => Some(sentence),
                Piece::Code | Piece::Table => None,
            })
            .collect()
    };
    let usual = Language::English.phrases().link;
    let sentences = say(usual);
    let language = language_of(&sentences.join(" "));
    match language.map(|language| language.phrases().link) {
        Some(link) if link != usual => (say(link), language),
        _ => (sentences, language),
    }
}

fn end_of(err: &VoiceError) -> ReadingEnd {
    match err {
        VoiceError::TooSlow => ReadingEnd::TooSlow,
        err => ReadingEnd::Failed(err.to_string()),
    }
}

fn read(
    speech: &mut Speech<'_>,
    (sentences, language): (&[String], Option<Language>),
    from: usize,
    stopped: &Receiver<()>,
    listener: &mut dyn Listener,
) -> ReadingEnd {
    let mut index = from.min(sentences.len());
    while let Some(sentence) = sentences.get(index) {
        let start_index = index;
        index += 1;
        let mut passage = Passage::new(sentence);
        let mut weights = vec![spoken_length(sentence).max(1)];
        while speech.can_join() {
            let Some(next) = sentences.get(index) else {
                break;
            };
            if !passage.add(next) {
                break;
            }
            weights.push(spoken_length(next).max(1));
            index += 1;
        }
        let enough = speech
            .plays_until()
            .and_then(|until| until.checked_sub(AHEAD));
        if !wait_until(enough, stopped, listener) {
            return ReadingEnd::Stopped;
        }
        let mut end = None;
        let mut marked = false;
        let tempo = speech.tempo();
        let said = speech.say(&passage, language, |pcm| {
            if !listener.is_wanted() || !matches!(stopped.try_recv(), Err(TryRecvError::Empty)) {
                end = Some(ReadingEnd::Stopped);
            } else if !pcm.is_empty() {
                if !marked {
                    listener.at(start_index, &weights, tempo);
                    marked = true;
                }
                if let Err(problem) = listener.sound(pcm) {
                    end = Some(ReadingEnd::Failed(problem));
                }
            }
            end.is_none()
        });
        if let Some(end) = end.or_else(|| said.err().as_ref().map(end_of)) {
            return end;
        }
    }
    if wait_until(speech.plays_until(), stopped, listener) {
        ReadingEnd::Done
    } else {
        ReadingEnd::Stopped
    }
}

/// Waits until `time`. Returns `false` as soon as nobody wants to hear more.
fn wait_until(time: Option<Instant>, stopped: &Receiver<()>, listener: &dyn Listener) -> bool {
    loop {
        if !listener.is_wanted() {
            return false;
        }
        let left = time.map_or(Duration::ZERO, |time| {
            time.saturating_duration_since(Instant::now())
        });
        match stopped.recv_timeout(left.min(LOOK)) {
            Err(RecvTimeoutError::Timeout) if left.is_zero() => return true,
            Err(RecvTimeoutError::Timeout) => {}
            Ok(()) | Err(RecvTimeoutError::Disconnected) => return false,
        }
    }
}
