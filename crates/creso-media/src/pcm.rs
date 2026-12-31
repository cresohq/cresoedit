//! Plays sound that arrives in pieces while it is made, such as speech.

use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::thread;
use std::time::Duration;

use rodio::{OutputStream, Sink, Source};

use crate::MediaError;

/// What the device may still have to play after it took the last sample.
const DEVICE_BUFFER: Duration = Duration::from_millis(100);

/// Stops a [`PcmOutput`] at once, from any thread and without waiting. Works before the output
/// is opened, too.
#[derive(Debug, Clone, Default)]
pub struct Silencer(Arc<Quiet>);

#[derive(Debug, Default)]
struct Quiet {
    /// Nothing plays any more.
    silent: AtomicBool,
    /// Nothing plays for now.
    held: AtomicBool,
    /// PCM bytes actually pulled by the audio device (excludes silence while waiting/held).
    played_bytes: AtomicU64,
}

impl Silencer {
    /// Plays nothing any more.
    pub fn silence(&self) {
        self.0.silent.store(true, Ordering::Release);
    }

    /// Plays nothing while `held`, and goes on where it was afterwards.
    pub fn hold(&self, held: bool) {
        self.0.held.store(held, Ordering::Release);
    }

    /// Whether this is the only copy left, so no output plays or will play with it.
    #[must_use]
    pub fn is_unused(&self) -> bool {
        Arc::strong_count(&self.0) == 1
    }

    /// Whether it was silenced.
    #[must_use]
    pub fn is_silent(&self) -> bool {
        self.0.silent.load(Ordering::Acquire)
    }

    /// How many PCM bytes have actually been played so far.
    #[must_use]
    pub fn played_bytes(&self) -> u64 {
        self.0.played_bytes.load(Ordering::Relaxed)
    }

    fn note_played(&self, bytes: u64) {
        self.0.played_bytes.fetch_add(bytes, Ordering::Relaxed);
    }

    fn is_held(&self) -> bool {
        self.0.held.load(Ordering::Acquire)
    }
}

/// An open output for one channel of 16-bit sound. Dropping it plays the rest.
#[derive(Debug)]
pub struct PcmOutput {
    pieces: Sender<Vec<u8>>,
}

impl PcmOutput {
    /// Opens the system's output for sound with `sample_rate` samples per second. Blocks until
    /// the device is open.
    ///
    /// # Errors
    /// Returns [`MediaError::Io`] when there is no device to play on.
    pub fn open(sample_rate: u32, silencer: Silencer) -> Result<Self, MediaError> {
        let (pieces, received) = channel();
        let (opened, result) = channel();
        // The device has to stay on one thread.
        thread::Builder::new()
            .name(String::from("creso-pcm-out"))
            .spawn(move || {
                let device = OutputStream::try_default()
                    .map_err(io::Error::other)
                    .and_then(|(stream, handle)| {
                        let sink = Sink::try_new(&handle).map_err(io::Error::other)?;
                        Ok((stream, sink))
                    });
                match device {
                    Ok((_stream, sink)) => {
                        let _ = opened.send(Ok(()));
                        sink.append(PcmSource::new(received, sample_rate, silencer));
                        sink.sleep_until_end();
                        thread::sleep(DEVICE_BUFFER);
                    }
                    Err(err) => {
                        let _ = opened.send(Err(err));
                    }
                }
            })?;
        result.recv().map_err(io::Error::other)??;
        Ok(Self { pieces })
    }

    /// Plays `pcm` (16-bit little-endian) after what is playing already. Returns `false` when
    /// the output was silenced or its device is gone.
    pub fn play(&self, pcm: Vec<u8>) -> bool {
        self.pieces.send(pcm).is_ok()
    }
}

/// Plays the pieces, and silence while the next one is not there yet. Never blocks.
#[derive(Debug)]
struct PcmSource {
    pieces: Receiver<Vec<u8>>,
    piece: std::vec::IntoIter<u8>,
    /// First byte of a sample whose second one is in the next piece.
    half: Option<u8>,
    sample_rate: u32,
    silencer: Silencer,
}

impl PcmSource {
    fn new(pieces: Receiver<Vec<u8>>, sample_rate: u32, silencer: Silencer) -> Self {
        Self {
            pieces,
            piece: Vec::new().into_iter(),
            half: None,
            sample_rate,
            silencer,
        }
    }
}

impl Iterator for PcmSource {
    type Item = i16;

    fn next(&mut self) -> Option<i16> {
        if self.silencer.is_silent() {
            return None;
        }
        if self.silencer.is_held() {
            return Some(0);
        }
        loop {
            for byte in self.piece.by_ref() {
                match self.half.take() {
                    Some(first) => {
                        self.silencer.note_played(2);
                        return Some(i16::from_le_bytes([first, byte]));
                    }
                    None => self.half = Some(byte),
                }
            }
            match self.pieces.try_recv() {
                Ok(piece) => self.piece = piece.into_iter(),
                Err(TryRecvError::Empty) => return Some(0),
                Err(TryRecvError::Disconnected) => return None,
            }
        }
    }
}

impl Source for PcmSource {
    fn current_frame_len(&self) -> Option<usize> {
        None
    }

    fn channels(&self) -> u16 {
        1
    }

    fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    fn total_duration(&self) -> Option<Duration> {
        None
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::channel;

    use super::{PcmSource, Silencer};

    #[test]
    fn plays_pieces_of_any_size_and_silence_between_them() {
        let (pieces, received) = channel();
        let mut source = PcmSource::new(received, 24_000, Silencer::default());
        assert_eq!(source.next(), Some(0), "nothing arrived yet");
        // The second sample is split between two pieces.
        let _ = pieces.send(vec![1, 0, 0xff]);
        assert_eq!(source.next(), Some(1));
        assert_eq!(source.next(), Some(0));
        let _ = pieces.send(vec![0xff, 3, 0]);
        drop(pieces);
        assert_eq!(source.next(), Some(-1));
        assert_eq!(source.next(), Some(3));
        assert_eq!(source.next(), None);
    }

    #[test]
    fn silencing_forgets_what_was_not_played() {
        let (pieces, received) = channel();
        let silencer = Silencer::default();
        let mut source = PcmSource::new(received, 24_000, silencer.clone());
        let _ = pieces.send(vec![1, 0, 2, 0]);
        assert_eq!(source.next(), Some(1));
        silencer.silence();
        assert_eq!(source.next(), None);
    }

    #[test]
    fn a_held_sound_goes_on_where_it_was() {
        let (pieces, received) = channel();
        let silencer = Silencer::default();
        let mut source = PcmSource::new(received, 24_000, silencer.clone());
        let _ = pieces.send(vec![1, 0, 2, 0]);
        assert_eq!(source.next(), Some(1));
        assert_eq!(silencer.played_bytes(), 2);
        silencer.hold(true);
        assert_eq!(source.next(), Some(0));
        assert_eq!(silencer.played_bytes(), 2);
        silencer.hold(false);
        assert_eq!(source.next(), Some(2));
        assert_eq!(silencer.played_bytes(), 4);
        silencer.hold(true);
        silencer.silence();
        assert_eq!(source.next(), None);
    }

    #[test]
    fn a_silencer_is_unused_once_its_sound_is_gone() {
        let (_pieces, received) = channel();
        let silencer = Silencer::default();
        let source = PcmSource::new(received, 24_000, silencer.clone());
        assert!(!silencer.is_unused());
        drop(source);
        assert!(silencer.is_unused());
    }
}
