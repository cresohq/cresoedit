//! The sound half of a [`crate::Player`]: one `ffmpeg` process writing PCM, read on a thread
//! into a queue that a `rodio` source plays. The samples the source hands to the speakers are
//! the playback clock while there is sound.

use std::io::{self, Read};
use std::path::Path;
use std::process::{Child, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, TryRecvError, channel, sync_channel};
use std::thread;
use std::time::Duration;

use rodio::{OutputStream, Sink, Source};
use tracing::{debug, warn};

use crate::MediaError;
use crate::args::{AUDIO_CHANNELS, AUDIO_RATE, audio_args, command};

/// Stereo frames per queued chunk (about 85 ms).
const CHUNK_FRAMES: usize = 4096;

/// Chunks decoded ahead (about 1.4 s).
const QUEUE_CHUNKS: usize = 16;

/// What the player asks of the output thread.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Control {
    Play,
    Pause,
    Volume(f32),
}

/// Counters shared by the source (on the audio device's thread) and the player.
#[derive(Debug, Default)]
pub(crate) struct AudioProgress {
    /// Samples (not frames) handed to the speakers.
    samples: AtomicU64,
    /// The sound ended, or no audio device could be opened.
    finished: AtomicBool,
    /// No audio device could be opened.
    no_device: AtomicBool,
}

impl AudioProgress {
    /// Playback time covered by the samples handed out so far.
    pub(crate) fn played(&self) -> Duration {
        let frames = self.samples.load(Ordering::Relaxed) / u64::from(AUDIO_CHANNELS);
        let rate = u64::from(AUDIO_RATE);
        Duration::from_secs(frames / rate)
            + Duration::from_nanos((frames % rate) * 1_000_000_000 / rate)
    }

    pub(crate) fn finished(&self) -> bool {
        self.finished.load(Ordering::Relaxed)
    }

    pub(crate) fn no_device(&self) -> bool {
        self.no_device.load(Ordering::Relaxed)
    }
}

/// A running sound decoder and its output.
#[derive(Debug)]
pub(crate) struct AudioOutput {
    control: std::sync::mpsc::Sender<Control>,
    pub(crate) progress: Arc<AudioProgress>,
    child: Option<Child>,
}

impl AudioOutput {
    /// Starts decoding `path` from `start`, paused unless `playing`.
    pub(crate) fn spawn(
        path: &Path,
        start: Duration,
        playing: bool,
        muted: bool,
    ) -> Result<Self, MediaError> {
        let mut child = command("ffmpeg")
            .args(audio_args(path, start))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(MediaError::from_spawn)?;
        let started = child
            .stdout
            .take()
            .ok_or_else(|| io::Error::other("ffmpeg stdout is not piped"))
            .and_then(|stdout| {
                let (chunk_tx, chunks) = sync_channel(QUEUE_CHUNKS);
                thread::Builder::new()
                    .name(String::from("creso-audio-read"))
                    .spawn(move || read_chunks(stdout, &chunk_tx))
                    .map(|_| chunks)
            });
        let chunks = match started {
            Ok(chunks) => chunks,
            Err(err) => {
                crate::args::reap(child);
                return Err(MediaError::Io(err));
            }
        };

        let progress = Arc::new(AudioProgress::default());
        let (control, control_rx) = channel();
        let source = PipeSource::new(chunks, Arc::clone(&progress));
        let output_progress = Arc::clone(&progress);
        let spawned = thread::Builder::new()
            .name(String::from("creso-audio-out"))
            .spawn(move || run_output(source, &control_rx, &output_progress, playing, muted));
        if let Err(err) = spawned {
            crate::args::reap(child);
            return Err(MediaError::Io(err));
        }
        Ok(Self {
            control,
            progress,
            child: Some(child),
        })
    }

    pub(crate) fn play(&self) {
        let _ = self.control.send(Control::Play);
    }

    pub(crate) fn pause(&self) {
        let _ = self.control.send(Control::Pause);
    }

    pub(crate) fn set_muted(&self, muted: bool) {
        let _ = self
            .control
            .send(Control::Volume(if muted { 0.0 } else { 1.0 }));
    }
}

/// Owns the output device (it must stay on one thread) until the player goes away. The device
/// opens on the first Play, so a paused tab holds no audio stream.
fn run_output(
    source: PipeSource,
    control: &Receiver<Control>,
    progress: &AudioProgress,
    playing: bool,
    muted: bool,
) {
    let mut volume = if muted { 0.0 } else { 1.0 };
    if !playing {
        loop {
            match control.recv() {
                Ok(Control::Play) => break,
                Ok(Control::Pause) => {}
                Ok(Control::Volume(next)) => volume = next,
                Err(_) => return,
            }
        }
    }
    let opened = OutputStream::try_default()
        .map_err(|err| err.to_string())
        .and_then(|(stream, handle)| {
            Sink::try_new(&handle)
                .map(|sink| (stream, sink))
                .map_err(|err| err.to_string())
        });
    let (_stream, sink) = match opened {
        Ok(opened) => opened,
        Err(err) => {
            warn!(%err, "no audio output");
            progress.no_device.store(true, Ordering::Relaxed);
            progress.finished.store(true, Ordering::Relaxed);
            return;
        }
    };
    sink.set_volume(volume);
    sink.append(source);
    // Ends when the player drops its sender.
    while let Ok(message) = control.recv() {
        match message {
            Control::Play => sink.play(),
            Control::Pause => sink.pause(),
            Control::Volume(volume) => sink.set_volume(volume),
        }
    }
    sink.stop();
}

/// Reads whole stereo frames until the process ends or the output goes away.
fn read_chunks(mut stdout: impl Read, tx: &SyncSender<Vec<i16>>) {
    let frame_bytes = 2 * usize::from(AUDIO_CHANNELS);
    let mut buffer = vec![0_u8; CHUNK_FRAMES * frame_bytes];
    let mut filled = 0;
    loop {
        let read = match buffer.get_mut(filled..).map(|rest| stdout.read(rest)) {
            Some(Ok(read)) => read,
            Some(Err(err)) if err.kind() == io::ErrorKind::Interrupted => continue,
            Some(Err(err)) => {
                debug!(%err, "audio decoder read failed");
                0
            }
            None => 0,
        };
        filled += read;
        let at_end = read == 0;
        if filled == buffer.len() || (at_end && filled > 0) {
            let whole = filled - filled % frame_bytes;
            let samples = buffer
                .get(..whole)
                .unwrap_or_default()
                .as_chunks::<2>()
                .0
                .iter()
                .map(|pair| i16::from_le_bytes(*pair))
                .collect();
            if tx.send(samples).is_err() {
                return;
            }
            filled = 0;
        }
        if at_end {
            return;
        }
    }
}

/// Plays queued chunks. Never blocks: when the decoder falls behind it plays silence that does
/// not count towards the clock.
#[derive(Debug)]
pub(crate) struct PipeSource {
    chunks: Receiver<Vec<i16>>,
    chunk: Vec<i16>,
    next: usize,
    /// Silent samples still owed to finish a frame (keeps left and right in step).
    silence: u16,
    progress: Arc<AudioProgress>,
}

impl PipeSource {
    pub(crate) const fn new(chunks: Receiver<Vec<i16>>, progress: Arc<AudioProgress>) -> Self {
        Self {
            chunks,
            chunk: Vec::new(),
            next: 0,
            silence: 0,
            progress,
        }
    }
}

impl Iterator for PipeSource {
    type Item = i16;

    fn next(&mut self) -> Option<i16> {
        if self.silence > 0 {
            self.silence -= 1;
            return Some(0);
        }
        loop {
            if let Some(&sample) = self.chunk.get(self.next) {
                self.next += 1;
                self.progress.samples.fetch_add(1, Ordering::Relaxed);
                return Some(sample);
            }
            match self.chunks.try_recv() {
                Ok(chunk) => {
                    self.chunk = chunk;
                    self.next = 0;
                }
                Err(TryRecvError::Empty) => {
                    self.silence = AUDIO_CHANNELS - 1;
                    return Some(0);
                }
                Err(TryRecvError::Disconnected) => {
                    self.progress.finished.store(true, Ordering::Relaxed);
                    return None;
                }
            }
        }
    }
}

impl Source for PipeSource {
    fn current_frame_len(&self) -> Option<usize> {
        None
    }

    fn channels(&self) -> u16 {
        AUDIO_CHANNELS
    }

    fn sample_rate(&self) -> u32 {
        AUDIO_RATE
    }

    fn total_duration(&self) -> Option<Duration> {
        None
    }
}

impl Drop for AudioOutput {
    fn drop(&mut self) {
        if let Some(child) = self.child.take() {
            crate::args::reap(child);
        }
    }
}

#[cfg(test)]
mod tests;
