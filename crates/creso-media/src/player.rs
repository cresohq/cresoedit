//! One playback session: a picture decoder, a sound decoder (either may be missing), and the
//! clock.

#[cfg(test)]
mod tests;

use std::path::Path;
use std::sync::mpsc::TryRecvError;
use std::time::{Duration, Instant};

use tracing::debug;

use crate::audio::AudioOutput;
use crate::clock::PlaybackClock;
use crate::geometry::{FrameSize, fit_within};
use crate::probe::MediaInfo;
use crate::video::{VideoDecoder, VideoMessage};
use crate::{DEFAULT_FPS, MAX_FPS, MAX_FRAME_SIZE, MediaError};

/// How a [`Player`] starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlayerOptions {
    /// Position to start from.
    pub start: Duration,
    /// Start playing at once (otherwise only the first frame is decoded).
    pub playing: bool,
    /// Start without sound.
    pub muted: bool,
}

/// A decoded picture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VideoFrame {
    /// Where in the file the frame belongs.
    pub position: Duration,
    /// Pixel size of [`Self::bgra`].
    pub size: FrameSize,
    /// Pixels in BGRA order, row by row.
    pub bgra: Vec<u8>,
}

/// A running playback session. Dropping it stops the processes (their decoders end them).
///
/// [`Player::start`] spawns processes and belongs off the UI thread; every other method only
/// looks at queues and counters and is cheap.
#[derive(Debug)]
pub struct Player {
    start: Duration,
    /// The picture; `None` for a sound file, which the sound alone drives.
    video: Option<Picture>,
    audio: Option<AudioOutput>,
    /// Times playback while there is no sound to follow.
    clock: PlaybackClock,
    playing: bool,
    /// The first frame was shown, or there is no picture to wait for.
    shown_first: bool,
    error: Option<String>,
    /// When the last sound of a file without a picture went to the device.
    sound_ended: Option<Instant>,
    /// Notices a sound device that stops taking samples.
    audio_watch: AudioWatch,
}

/// The picture half of a session.
#[derive(Debug)]
struct Picture {
    decoder: VideoDecoder,
    fps: f64,
    size: FrameSize,
    next_index: u64,
    /// The next frame, decoded but not due yet.
    pending: Option<VideoFrame>,
    done: bool,
}

/// How long a sound file keeps its device after the last sample was handed over, so the
/// device's buffer plays out.
const SOUND_TAIL: Duration = Duration::from_millis(200);

/// How long the sound may stand still during playback before the wall clock takes over.
const AUDIO_STALL: Duration = Duration::from_secs(2);

/// When the sound last moved during playback, to notice a device that stopped taking samples.
#[derive(Debug, Clone, Copy)]
pub(crate) struct AudioWatch {
    played: Duration,
    since: Instant,
    running: bool,
}

impl AudioWatch {
    pub(crate) const fn new(now: Instant) -> Self {
        Self {
            played: Duration::ZERO,
            since: now,
            running: false,
        }
    }

    /// Whether the sound stood still for longer than [`AUDIO_STALL`] of running playback, given
    /// how much it has `played` by `now`. Time paused or before the first frame never counts,
    /// even when nobody asked in between.
    pub(crate) fn stalled(&mut self, played: Duration, running: bool, now: Instant) -> bool {
        if played != self.played || !running || !self.running {
            self.played = played;
            self.since = now;
        }
        self.running = running;
        now.saturating_duration_since(self.since) > AUDIO_STALL
    }
}

/// Frame rate the decoder produces for a file that states `fps`.
pub(crate) fn output_fps(fps: Option<f64>) -> f64 {
    fps.filter(|fps| fps.is_finite() && *fps > 0.0)
        .map_or(DEFAULT_FPS, |fps| fps.min(MAX_FPS))
}

/// Where frame `index` belongs when decoding started at `start` with `fps` frames a second.
pub(crate) fn frame_position(start: Duration, index: u64, fps: f64) -> Duration {
    let index = f64::from(u32::try_from(index).unwrap_or(u32::MAX));
    let offset = Duration::try_from_secs_f64(index / fps).unwrap_or_default();
    start + offset
}

impl Player {
    /// Starts decoding `path` (described by `info`) as `options` say.
    ///
    /// # Errors
    ///
    /// [`MediaError::ToolMissing`] without `ffmpeg`, [`MediaError::Io`] when a process or thread
    /// cannot start. A missing sound device is not an error here: a video plays silently, a
    /// sound file reports it through [`Self::error`].
    pub fn start(
        path: &Path,
        info: &MediaInfo,
        options: PlayerOptions,
    ) -> Result<Self, MediaError> {
        let video = match &info.video {
            Some(stream) => {
                let size = fit_within(stream.size, MAX_FRAME_SIZE);
                let fps = output_fps(stream.fps);
                Some(Picture {
                    decoder: VideoDecoder::spawn(path, options.start, size, fps)?,
                    fps,
                    size,
                    next_index: 0,
                    pending: None,
                    done: false,
                })
            }
            None => None,
        };
        let audio = if info.has_audio() {
            match AudioOutput::spawn(path, options.start, options.playing, options.muted) {
                Ok(audio) => Some(audio),
                Err(err) if video.is_none() => return Err(err),
                Err(err) => {
                    debug!(%err, "playing without sound");
                    None
                }
            }
        } else {
            None
        };
        Ok(Self {
            start: options.start,
            shown_first: video.is_none(),
            video,
            audio,
            clock: PlaybackClock::paused_at(options.start),
            playing: options.playing,
            error: None,
            sound_ended: None,
            audio_watch: AudioWatch::new(Instant::now()),
        })
    }

    /// Returns `true` while playing (not paused).
    pub const fn is_playing(&self) -> bool {
        self.playing
    }

    /// Frames per second the decoder produces; `None` without a picture.
    pub fn fps(&self) -> Option<f64> {
        self.video.as_ref().map(|picture| picture.fps)
    }

    /// Why the file could not be played, once [`Self::finished`] returned `true`.
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// Resumes playback.
    pub fn play(&mut self) {
        self.playing = true;
        if let Some(audio) = &self.audio {
            audio.play();
        }
        if self.shown_first {
            self.clock.play(Instant::now());
        }
    }

    /// Pauses playback.
    pub fn pause(&mut self) {
        self.playing = false;
        if let Some(audio) = &self.audio {
            audio.pause();
        }
        self.clock.pause(Instant::now());
    }

    /// Turns the sound off or on (playback keeps its pace either way).
    pub fn set_muted(&self, muted: bool) {
        if let Some(audio) = &self.audio {
            audio.set_muted(muted);
        }
    }

    /// The current playback position.
    pub fn position(&mut self) -> Duration {
        let now = Instant::now();
        if let Some(audio) = &self.audio {
            let played = audio.progress.played();
            let audio_position = self.start + played;
            if self.video.is_none() {
                // Nothing else to time: the position waits with the sound.
                return audio_position;
            }
            let running = self.playing && self.shown_first;
            let stalled = self.audio_watch.stalled(played, running, now);
            if !audio.progress.finished() && !stalled {
                return audio_position;
            }
            // The sound ended, there is no device, or it stopped taking samples: the wall clock
            // carries on from where the sound stopped.
            debug!(stalled, "sound no longer drives the video clock");
            self.clock = PlaybackClock::paused_at(audio_position);
            if self.playing && self.shown_first {
                self.clock.play(now);
            }
            self.audio = None;
        }
        self.clock.position(now)
    }

    /// The newest frame that is due, if one arrived since the last call. The first frame is
    /// due at once. Never blocks.
    pub fn take_due_frame(&mut self) -> Option<VideoFrame> {
        let mut due = None;
        loop {
            if !self.receive() {
                break;
            }
            let position = self.position();
            let shown_first = self.shown_first;
            let Some(frame) = self.video.as_mut().and_then(|picture| {
                picture
                    .pending
                    .take_if(|frame| !shown_first || frame.position <= position)
            }) else {
                break;
            };
            due = Some(frame);
            if !shown_first {
                self.shown_first = true;
                if self.playing {
                    self.clock.play(Instant::now());
                }
                break;
            }
        }
        due
    }

    /// Returns `true` at the end: every frame was shown, the sound of a file without a picture
    /// played out, or nothing could be played ([`Self::error`] then says why).
    pub fn finished(&mut self) -> bool {
        if let Some(picture) = &self.video {
            return picture.done && picture.pending.is_none();
        }
        let Some(audio) = &self.audio else {
            return true;
        };
        if !audio.progress.finished() {
            return false;
        }
        if audio.progress.no_device() {
            self.error = Some(String::from("no sound output device is available"));
            return true;
        }
        if self.start.is_zero() && audio.progress.played().is_zero() {
            self.error = Some(String::from("FFmpeg decoded no sound"));
            return true;
        }
        let now = Instant::now();
        let ended = *self.sound_ended.get_or_insert(now);
        now.saturating_duration_since(ended) >= SOUND_TAIL
    }

    /// Makes sure a decoded frame is pending; `false` when none is ready.
    fn receive(&mut self) -> bool {
        let Some(picture) = self.video.as_mut() else {
            return false;
        };
        if picture.pending.is_some() {
            return true;
        }
        if picture.done {
            return false;
        }
        match picture.decoder.frames.try_recv() {
            Ok(VideoMessage::Frame(bgra)) => {
                let position = frame_position(self.start, picture.next_index, picture.fps);
                picture.next_index += 1;
                picture.pending = Some(VideoFrame {
                    position,
                    size: picture.size,
                    bgra,
                });
                true
            }
            Ok(VideoMessage::Failed(reason)) => {
                self.error = Some(reason);
                picture.done = true;
                false
            }
            Err(TryRecvError::Empty) => false,
            Err(TryRecvError::Disconnected) => {
                picture.done = true;
                false
            }
        }
    }
}
