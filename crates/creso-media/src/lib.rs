//! Local video and sound playback for CresoEdit's media tabs, without UI.
//!
//! Decoding goes through the system `ffmpeg` and `ffprobe` binaries, so no codec ships inside
//! the app. [`probe()`] reads a file's streams; a [`Player`] runs one `ffmpeg` process for the
//! picture (raw BGRA frames on a pipe) and one for the sound (PCM played with `rodio`), keeps a
//! clock, and hands out the frame that is due. Seeking starts new processes at the new position.
//! A file without a picture plays its sound alone. [`PcmOutput`] plays sound that something else
//! makes, such as speech, without `ffmpeg`.
//!
//! Everything here blocks or spawns threads: call it off the UI thread, except the cheap
//! [`Player`] methods documented as non-blocking.

mod args;
mod audio;
mod clock;
mod geometry;
pub mod install;
mod pcm;
mod player;
mod probe;
mod video;

use std::time::Duration;

pub use clock::PlaybackClock;
pub use geometry::{FrameSize, fit_within};
pub use pcm::{PcmOutput, Silencer};
pub use player::{Player, PlayerOptions, VideoFrame};
pub use probe::{MediaInfo, VideoStream, parse_probe_output, probe};

/// Largest picture the decoder produces; larger videos are scaled down to fit.
pub const MAX_FRAME_SIZE: FrameSize = FrameSize {
    width: 1920,
    height: 1080,
};

/// Highest frame rate the decoder produces; faster videos drop frames.
pub const MAX_FPS: f64 = 60.0;

/// Frame rate used when the file does not state one.
pub const DEFAULT_FPS: f64 = 30.0;

/// Why a file cannot be played.
#[derive(Debug, thiserror::Error)]
pub enum MediaError {
    /// `ffmpeg` or `ffprobe` is not installed (or not on the search path).
    #[error("FFmpeg is not installed. Playback needs `ffmpeg` and `ffprobe` on the PATH.")]
    ToolMissing,
    /// `ffprobe` could not read the file.
    #[error("FFmpeg cannot read this file: {0}")]
    Unreadable(String),
    /// The file has neither a picture nor sound.
    #[error("This file has no picture or sound.")]
    NoStreams,
    /// Starting or talking to a process failed.
    #[error("{0}")]
    Io(#[from] std::io::Error),
}

impl MediaError {
    /// Why a decoder process did not start.
    fn from_spawn(err: std::io::Error) -> Self {
        match err.kind() {
            std::io::ErrorKind::NotFound => Self::ToolMissing,
            _ => Self::Io(err),
        }
    }

    /// Whether `FFmpeg` itself is missing, so installing it helps (rather than a problem with the
    /// file or the system).
    #[must_use]
    pub const fn is_tool_missing(&self) -> bool {
        matches!(self, Self::ToolMissing)
    }
}

/// Size and modification time of `path`, to tell whether the file really changed. Blocking.
pub fn file_stamp(path: &std::path::Path) -> Option<(u64, std::time::SystemTime)> {
    let metadata = std::fs::metadata(path).ok()?;
    Some((metadata.len(), metadata.modified().ok()?))
}

/// Formats a playback position as `m:ss` (or `h:mm:ss` from one hour on).
pub fn format_timestamp(position: Duration) -> String {
    let total = position.as_secs();
    let (hours, minutes, seconds) = (total / 3600, (total / 60) % 60, total % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Error, ErrorKind};
    use std::time::Duration;

    use super::{MediaError, format_timestamp};

    #[test]
    fn only_a_program_that_is_not_there_counts_as_missing() {
        assert!(MediaError::from_spawn(Error::from(ErrorKind::NotFound)).is_tool_missing());
        for other in [
            MediaError::from_spawn(Error::from(ErrorKind::PermissionDenied)),
            MediaError::Unreadable(String::from("moov atom not found")),
            MediaError::NoStreams,
        ] {
            assert!(!other.is_tool_missing(), "{other}");
        }
    }

    #[test]
    fn formats_minutes_and_hours() {
        assert_eq!(format_timestamp(Duration::ZERO), "0:00");
        assert_eq!(format_timestamp(Duration::from_millis(65_900)), "1:05");
        assert_eq!(format_timestamp(Duration::from_secs(3_600 + 62)), "1:01:02");
    }
}
