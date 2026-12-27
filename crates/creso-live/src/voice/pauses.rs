//! Cuts silence out of generated speech, and notices when the model no longer says anything.
//!
//! The model often starts with up to a second of silence, which would eat the whole gain of
//! streaming, and sometimes does not stop after a short sentence.

use super::tempo::Tempo;

/// Bytes of 10 ms at 24 kHz, 16 bit, mono.
const FRAME: usize = 480;
/// Loudest sample of a frame that still counts as silence.
const QUIET: u16 = 400;
/// Silence kept before the first word and inside a sentence, in frames.
const LEAD_FRAMES: usize = 4;
const LONGEST_PAUSE: usize = 45;
/// Silence after which the sentence counts as finished, in frames.
const END_FRAMES: usize = 130;
/// The same when more sentences may follow: between two of them the model pauses for up to 1.5
/// seconds, and stopping there would lose the rest.
const PASSAGE_END_FRAMES: usize = 400;

/// What to do with the speech so far.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Next {
    /// Keep generating; these bytes can be played.
    Play(Vec<u8>),
    /// The sentence is over.
    Stop,
}

/// Works on 16-bit little-endian mono PCM in chunks of any size.
#[derive(Debug)]
pub(super) struct Pauses {
    /// [`LONGEST_PAUSE`] and [`END_FRAMES`] at the tempo of the speech.
    longest_pause: usize,
    end_frames: usize,
    /// Bytes of an incomplete frame.
    rest: Vec<u8>,
    /// Silent frames not handed out yet.
    held: Vec<u8>,
    started: bool,
    quiet_frames: usize,
}

impl Pauses {
    /// For this many sentences of speech that already has this `tempo`.
    pub(super) fn new(tempo: Tempo, sentences: usize) -> Self {
        let end_frames = if sentences > 1 {
            PASSAGE_END_FRAMES
        } else {
            END_FRAMES
        };
        Self {
            longest_pause: tempo.length(LONGEST_PAUSE),
            end_frames: tempo.length(end_frames),
            rest: Vec::new(),
            held: Vec::new(),
            started: false,
            quiet_frames: 0,
        }
    }

    pub(super) fn push(&mut self, bytes: &[u8]) -> Next {
        self.rest.extend_from_slice(bytes);
        let whole = self.rest.len() - self.rest.len() % FRAME;
        let tail = self.rest.split_off(whole);
        let frames = std::mem::replace(&mut self.rest, tail);
        let mut out = Vec::with_capacity(frames.len());
        for frame in frames.as_chunks::<FRAME>().0 {
            if is_quiet(frame) {
                self.quiet_frames += 1;
                if self.started && self.quiet_frames >= self.end_frames {
                    return Next::Stop;
                }
                self.held.extend_from_slice(frame);
                let keep = if self.started {
                    self.longest_pause
                } else {
                    LEAD_FRAMES
                } * FRAME;
                if self.held.len() > keep {
                    self.held.drain(..self.held.len() - keep);
                }
            } else {
                out.append(&mut self.held);
                out.extend_from_slice(frame);
                self.started = true;
                self.quiet_frames = 0;
            }
        }
        Next::Play(out)
    }
}

/// How many bytes of silence `sound`, made of whole frames, starts with.
pub(super) fn leading_silence(sound: &[u8]) -> usize {
    let frames = sound.as_chunks::<FRAME>().0;
    frames.iter().take_while(|frame| is_quiet(*frame)).count() * FRAME
}

fn is_quiet(frame: &[u8]) -> bool {
    let samples = frame.as_chunks::<2>().0;
    samples
        .iter()
        .all(|sample| i16::from_le_bytes(*sample).unsigned_abs() < QUIET)
}

#[cfg(test)]
mod tests {
    use super::{END_FRAMES, FRAME, LEAD_FRAMES, LONGEST_PAUSE, Next, PASSAGE_END_FRAMES, Pauses};
    use crate::voice::tempo::Tempo;

    fn frames(count: usize, sample: i16) -> Vec<u8> {
        sample.to_le_bytes().repeat(FRAME / 2 * count)
    }

    fn played(pauses: &mut Pauses, bytes: &[u8]) -> Option<usize> {
        match pauses.push(bytes) {
            Next::Play(bytes) => Some(bytes.len() / FRAME),
            Next::Stop => None,
        }
    }

    #[test]
    fn silence_before_the_first_word_is_cut() {
        let mut pauses = Pauses::new(Tempo::NORMAL, 1);
        assert_eq!(played(&mut pauses, &frames(90, 10)), Some(0));
        assert_eq!(played(&mut pauses, &frames(5, 4000)), Some(LEAD_FRAMES + 5));
    }

    #[test]
    fn long_pauses_are_shortened_and_short_ones_kept() {
        let mut pauses = Pauses::new(Tempo::NORMAL, 1);
        assert_eq!(played(&mut pauses, &frames(1, 4000)), Some(1));
        assert_eq!(played(&mut pauses, &frames(20, 0)), Some(0));
        assert_eq!(played(&mut pauses, &frames(1, -4000)), Some(21));
        assert_eq!(played(&mut pauses, &frames(END_FRAMES - 1, 0)), Some(0));
        assert_eq!(
            played(&mut pauses, &frames(1, 4000)),
            Some(LONGEST_PAUSE + 1)
        );
    }

    #[test]
    fn a_model_that_went_quiet_is_stopped() {
        let mut pauses = Pauses::new(Tempo::NORMAL, 1);
        assert_eq!(
            played(&mut pauses, &frames(END_FRAMES * 2, 0)),
            Some(0),
            "not started"
        );
        assert_eq!(played(&mut pauses, &frames(1, 4000)), Some(LEAD_FRAMES + 1));
        assert_eq!(played(&mut pauses, &frames(END_FRAMES, 0)), None);
    }

    #[test]
    fn a_long_pause_between_sentences_is_not_the_end() {
        let mut pauses = Pauses::new(Tempo::NORMAL, 2);
        assert_eq!(played(&mut pauses, &frames(1, 4000)), Some(1));
        assert_eq!(played(&mut pauses, &frames(200, 0)), Some(0));
        assert_eq!(
            played(&mut pauses, &frames(1, 4000)),
            Some(LONGEST_PAUSE + 1)
        );
        assert_eq!(played(&mut pauses, &frames(PASSAGE_END_FRAMES, 0)), None);
    }

    #[test]
    fn fast_speech_has_short_pauses() {
        let mut pauses = Pauses::new(Tempo::new(200), 1);
        assert_eq!(played(&mut pauses, &frames(1, 4000)), Some(1));
        assert_eq!(played(&mut pauses, &frames(END_FRAMES / 2 - 1, 0)), Some(0));
        assert_eq!(
            played(&mut pauses, &frames(1, 4000)),
            Some(LONGEST_PAUSE / 2 + 1)
        );
        assert_eq!(played(&mut pauses, &frames(END_FRAMES / 2, 0)), None);
    }

    #[test]
    fn chunks_of_any_size_give_the_same_sound() {
        let mut speech = frames(30, 0);
        speech.extend(frames(3, 5000));
        speech.extend(frames(10, 100));
        speech.extend(frames(2, 5000));
        let whole = Pauses::new(Tempo::NORMAL, 1).push(&speech);
        let mut pauses = Pauses::new(Tempo::NORMAL, 1);
        let mut joined = Vec::new();
        for chunk in speech.chunks(333) {
            if let Next::Play(bytes) = pauses.push(chunk) {
                joined.extend(bytes);
            }
        }
        assert_eq!(whole, Next::Play(joined));
    }
}
