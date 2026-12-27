//! Reads a file's streams with `ffprobe`.

#[cfg(test)]
mod tests;

use std::path::Path;
use std::time::Duration;

use serde::Deserialize;

use crate::MediaError;
use crate::args::{command, input_arg};
use crate::geometry::FrameSize;

/// The picture stream a video tab shows.
#[derive(Debug, Clone, PartialEq)]
pub struct VideoStream {
    /// Size as displayed (width and height swapped for videos recorded upright).
    pub size: FrameSize,
    /// Frames per second, when the file states it.
    pub fps: Option<f64>,
    /// Codec name, e.g. `h264`.
    pub codec: String,
}

/// What a media tab needs to know about a file.
#[derive(Debug, Clone, PartialEq)]
pub struct MediaInfo {
    /// Length of the file, when known.
    pub duration: Option<Duration>,
    /// The first picture stream (cover images excluded), `None` for sound files.
    pub video: Option<VideoStream>,
    /// Codec of the first sound stream, `None` for silent files.
    pub audio_codec: Option<String>,
}

impl MediaInfo {
    /// Returns `true` when the file has a sound stream.
    pub const fn has_audio(&self) -> bool {
        self.audio_codec.is_some()
    }
}

/// Runs `ffprobe` on `path`. Blocking: call it off the UI thread.
///
/// # Errors
///
/// [`MediaError::ToolMissing`] without `ffprobe`, [`MediaError::Unreadable`] when it rejects the
/// file, [`MediaError::NoStreams`] for files without a picture or sound.
pub fn probe(path: &Path) -> Result<MediaInfo, MediaError> {
    let output = command("ffprobe")
        .args([
            "-v",
            "error",
            "-print_format",
            "json",
            "-show_format",
            "-show_streams",
        ])
        .arg(input_arg(path))
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(MediaError::from_spawn)?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(MediaError::Unreadable(reason_line(&stderr, path)));
    }
    parse_probe_output(&String::from_utf8_lossy(&output.stdout))
}

/// The last non-empty line of `ffprobe`'s error output (the actual reason), without the
/// input argument in front of it: the tab already shows which file it is.
fn reason_line(stderr: &str, path: &Path) -> String {
    let input = input_arg(path);
    let input = input.to_string_lossy();
    stderr
        .lines()
        .map(str::trim)
        .rfind(|line| !line.is_empty())
        .map_or("unknown error", |line| {
            line.strip_prefix(input.as_ref())
                .and_then(|rest| rest.strip_prefix(": "))
                .unwrap_or(line)
        })
        .to_owned()
}

#[derive(Deserialize)]
struct ProbeJson {
    #[serde(default)]
    streams: Vec<StreamJson>,
    #[serde(default)]
    format: Option<FormatJson>,
}

#[derive(Deserialize)]
struct FormatJson {
    duration: Option<String>,
}

#[derive(Deserialize)]
struct StreamJson {
    codec_type: Option<String>,
    codec_name: Option<String>,
    width: Option<u32>,
    height: Option<u32>,
    avg_frame_rate: Option<String>,
    sample_aspect_ratio: Option<String>,
    r_frame_rate: Option<String>,
    duration: Option<String>,
    #[serde(default)]
    disposition: Option<DispositionJson>,
    #[serde(default)]
    side_data_list: Vec<SideDataJson>,
    #[serde(default)]
    tags: Option<TagsJson>,
}

#[derive(Deserialize)]
struct DispositionJson {
    #[serde(default)]
    attached_pic: u8,
}

#[derive(Deserialize)]
struct SideDataJson {
    rotation: Option<f64>,
}

#[derive(Deserialize)]
struct TagsJson {
    rotate: Option<String>,
}

impl StreamJson {
    fn is(&self, kind: &str) -> bool {
        self.codec_type.as_deref() == Some(kind)
    }

    fn is_cover(&self) -> bool {
        self.disposition
            .as_ref()
            .is_some_and(|d| d.attached_pic != 0)
    }

    /// The stream as shown on screen; `None` when it states no size.
    fn picture(&self) -> Option<VideoStream> {
        let (width, height) = (self.width?, self.height?);
        let width = self
            .sample_aspect_ratio
            .as_deref()
            .and_then(|sar| sar.split_once(':'))
            .and_then(|(num, den)| {
                Some((
                    num.trim().parse::<u64>().ok()?,
                    den.trim().parse::<u64>().ok()?,
                ))
            })
            .filter(|&(num, den)| num > 0 && den > 0)
            .map_or(width, |(num, den)| {
                u32::try_from(u64::from(width) * num / den).unwrap_or(width)
            });
        let quarter_turns = (self.rotation() / 90.0).round().rem_euclid(2.0);
        let size = if quarter_turns > 0.5 {
            FrameSize {
                width: height,
                height: width,
            }
        } else {
            FrameSize { width, height }
        };
        let fps = self
            .avg_frame_rate
            .as_deref()
            .and_then(parse_rate)
            .or_else(|| self.r_frame_rate.as_deref().and_then(parse_rate));
        Some(VideoStream {
            size,
            fps,
            codec: self.codec_name.clone().unwrap_or_default(),
        })
    }

    /// Rotation in degrees from the display matrix or the legacy `rotate` tag.
    fn rotation(&self) -> f64 {
        self.side_data_list
            .iter()
            .find_map(|data| data.rotation)
            .or_else(|| {
                self.tags
                    .as_ref()
                    .and_then(|tags| tags.rotate.as_deref())
                    .and_then(|rotate| rotate.trim().parse().ok())
            })
            .unwrap_or(0.0)
    }
}

/// Parses `ffprobe -print_format json -show_format -show_streams` output.
///
/// # Errors
///
/// [`MediaError::Unreadable`] for malformed output, [`MediaError::NoStreams`] when neither a
/// picture stream (other than a cover image) nor a sound stream is listed.
pub fn parse_probe_output(json: &str) -> Result<MediaInfo, MediaError> {
    let parsed: ProbeJson =
        serde_json::from_str(json).map_err(|err| MediaError::Unreadable(err.to_string()))?;
    let picture = parsed
        .streams
        .iter()
        .find(|stream| stream.is("video") && !stream.is_cover())
        .and_then(|stream| Some((stream, stream.picture()?)));
    let sound = parsed.streams.iter().find(|stream| stream.is("audio"));
    let main = picture
        .as_ref()
        .map(|(stream, _)| *stream)
        .or(sound)
        .ok_or(MediaError::NoStreams)?;
    let duration = parsed
        .format
        .as_ref()
        .and_then(|format| format.duration.as_deref())
        .or(main.duration.as_deref())
        .and_then(parse_seconds);
    Ok(MediaInfo {
        duration,
        audio_codec: sound.map(|stream| stream.codec_name.clone().unwrap_or_default()),
        video: picture.map(|(_, video)| video),
    })
}

/// Parses a rational like `30000/1001`; `None` for `0/0` and other non-rates.
pub(crate) fn parse_rate(rate: &str) -> Option<f64> {
    let (num, den) = rate.split_once('/').unwrap_or((rate, "1"));
    let num: f64 = num.trim().parse().ok()?;
    let den: f64 = den.trim().parse().ok()?;
    let fps = num / den;
    (fps.is_finite() && fps > 0.0).then_some(fps)
}

/// Parses a non-negative number of seconds like `12.480000`.
fn parse_seconds(seconds: &str) -> Option<Duration> {
    let seconds: f64 = seconds.trim().parse().ok()?;
    Duration::try_from_secs_f64(seconds).ok()
}
