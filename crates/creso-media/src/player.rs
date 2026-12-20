//! One playback session: a picture decoder, an optional sound decoder, and the clock.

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
    fps: f64,
    size: FrameSize,
    video: VideoDecoder,
    audio: Option<AudioOutput>,
    /// Times playback while there is no sound to follow.
    clock: PlaybackClock,
    playing: bool,
    next_index: u64,
    /// The next frame, decoded but not due yet.
    pending: Option<VideoFrame>,
    video_done: bool,
    shown_first: bool,
    error: Option<String>,
    /// Notices a sound device that stops taking samples.
    audio_watch: AudioWatch,
}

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
    /// cannot start. A missing sound device is not an error: the video plays silently.
    pub fn start(
        path: &Path,
        info: &MediaInfo,
        options: PlayerOptions,
    ) -> Result<Self, MediaError> {
        let size = fit_within(info.video.size, MAX_FRAME_SIZE);
        let fps = output_fps(info.video.fps);
        let video = VideoDecoder::spawn(path, options.start, size, fps)?;
        let audio = if info.has_audio() {
            match AudioOutput::spawn(path, options.start, options.playing, options.muted) {
                Ok(audio) => Some(audio),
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
            fps,
            size,
            video,
            audio,
            clock: PlaybackClock::paused_at(options.start),
            playing: options.playing,
            next_index: 0,
            pending: None,
            video_done: false,
            shown_first: false,
            error: None,
            audio_watch: AudioWatch::new(Instant::now()),
        })
    }

    /// Returns `true` while playing (not paused).
    pub const fn is_playing(&self) -> bool {
        self.playing
    }

    /// Pixel size of the frames.
    pub const fn frame_size(&self) -> FrameSize {
        self.size
    }

    /// Frames per second the decoder produces.
    pub const fn fps(&self) -> f64 {
        self.fps
    }

    /// Why the picture could not be decoded, once the decoder gave up.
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
            if self.pending.is_none() && !self.receive() {
                break;
            }
            let position = self.position();
            let Some(frame) = self
                .pending
                .take_if(|frame| !self.shown_first || frame.position <= position)
            else {
                break;
            };
            if !self.shown_first {
                self.shown_first = true;
                if self.playing {
                    self.clock.play(Instant::now());
                }
                due = Some(frame);
                break;
            }
            due = Some(frame);
        }
        due
    }

    /// Returns `true` when every frame was shown (end of file or decoder failure).
    pub const fn finished(&self) -> bool {
        self.video_done && self.pending.is_none()
    }

    /// Moves one decoded frame into `pending`; `false` when none is ready.
    fn receive(&mut self) -> bool {
        if self.video_done {
            return false;
        }
        match self.video.frames.try_recv() {
            Ok(VideoMessage::Frame(bgra)) => {
                let position = frame_position(self.start, self.next_index, self.fps);
                self.next_index += 1;
                self.pending = Some(VideoFrame {
                    position,
                    size: self.size,
                    bgra,
                });
                true
            }
            Ok(VideoMessage::Failed(reason)) => {
                self.error = Some(reason);
                self.video_done = true;
                false
            }
            Err(TryRecvError::Empty) => false,
            Err(TryRecvError::Disconnected) => {
                self.video_done = true;
                false
            }
        }
    }
}
