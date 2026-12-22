//! Command lines for `ffmpeg` and `ffprobe`.

use std::ffi::OsString;
use std::path::Path;
use std::process::{Child, Command};
use std::time::Duration;

use crate::geometry::FrameSize;

/// Sample rate of the decoded sound.
pub(crate) const AUDIO_RATE: u32 = 48_000;

/// Channels of the decoded sound (stereo, mixed down or up by `ffmpeg`).
pub(crate) const AUDIO_CHANNELS: u16 = 2;

/// `CREATE_NO_WINDOW`: `ffmpeg` and `ffprobe` talk through pipes, so they get no console window.
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// A command for `program` that finds it on the enriched search path (apps started from a
/// launcher get a bare `PATH`). On Windows it opens no console window.
pub(crate) fn command(program: &str) -> Command {
    let mut command = Command::new(program);
    creso_core::search_path::apply(&mut command);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, CREATE_NO_WINDOW);
    command
}

/// Ends `child` and collects its exit status on a short-lived thread, so dropping a player never
/// waits for a process.
pub(crate) fn reap(mut child: Child) {
    let spawned = std::thread::Builder::new()
        .name(String::from("creso-ffmpeg-reap"))
        .spawn(move || {
            let _ = child.kill();
            let _ = child.wait();
        });
    if let Err(err) = spawned {
        tracing::debug!(%err, "could not reap ffmpeg");
    }
}

/// The input argument for `path`. The `file:` prefix keeps names that start with `-` or
/// contain `:` from being read as options or protocols.
pub(crate) fn input_arg(path: &Path) -> OsString {
    let mut arg = OsString::from("file:");
    arg.push(path.as_os_str());
    arg
}

/// Shared start of every decode: quiet, no keyboard input, seek to `start` before opening.
fn decode_prefix(path: &Path, start: Duration) -> Vec<OsString> {
    let mut args: Vec<OsString> = ["-nostdin", "-hide_banner", "-v", "error", "-ss"]
        .into_iter()
        .map(OsString::from)
        .collect();
    args.push(format!("{:.3}", start.as_secs_f64()).into());
    args.push("-i".into());
    args.push(input_arg(path));
    args
}

/// Arguments that decode the first picture stream of `path` from `start` as raw BGRA frames of
/// exactly `size` at a constant `fps`, written to standard output.
pub(crate) fn video_args(path: &Path, start: Duration, size: FrameSize, fps: f64) -> Vec<OsString> {
    let FrameSize { width, height } = size;
    // Letterboxing keeps the frame size exact even when the display size guess was off.
    let filter = format!(
        "fps={fps:.3},scale=iw*sar:ih,setsar=1,\
         scale={width}:{height}:force_original_aspect_ratio=decrease,\
         pad={width}:{height}:(ow-iw)/2:(oh-ih)/2,format=bgra"
    );
    let mut args = decode_prefix(path, start);
    args.extend(
        [
            "-map", "0:V:0", "-an", "-sn", "-dn", "-vf", &filter, "-f", "rawvideo", "-pix_fmt",
            "bgra", "pipe:1",
        ]
        .into_iter()
        .map(OsString::from),
    );
    args
}

/// Arguments that decode the first sound stream of `path` from `start` as interleaved 16-bit
/// stereo PCM at [`AUDIO_RATE`], written to standard output.
pub(crate) fn audio_args(path: &Path, start: Duration) -> Vec<OsString> {
    let mut args = decode_prefix(path, start);
    let rate = AUDIO_RATE.to_string();
    let channels = AUDIO_CHANNELS.to_string();
    args.extend(
        [
            "-map", "0:a:0", "-vn", "-sn", "-dn", "-ac", &channels, "-ar", &rate, "-f", "s16le",
            "pipe:1",
        ]
        .into_iter()
        .map(OsString::from),
    );
    args
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::time::Duration;

    use super::{audio_args, input_arg, video_args};
    use crate::geometry::FrameSize;

    fn joined(args: &[std::ffi::OsString]) -> String {
        args.iter()
            .map(|arg| arg.to_string_lossy())
            .collect::<Vec<_>>()
            .join(" ")
    }

    #[test]
    fn video_args_seek_scale_and_pipe_bgra() {
        let size = FrameSize {
            width: 640,
            height: 360,
        };
        let args = video_args(
            Path::new("/v/-clip.mp4"),
            Duration::from_millis(1_500),
            size,
            30.0,
        );
        let line = joined(&args);
        assert!(line.starts_with("-nostdin -hide_banner -v error -ss 1.500 -i file:/v/-clip.mp4 "));
        assert!(line.contains("-map 0:V:0 -an"));
        assert!(line.contains("fps=30.000,scale=iw*sar:ih,setsar=1,"));
        assert!(line.contains("scale=640:360:force_original_aspect_ratio=decrease,"));
        assert!(line.contains("pad=640:360:"));
        assert!(line.ends_with("-f rawvideo -pix_fmt bgra pipe:1"));
    }

    #[test]
    fn audio_args_pick_first_sound_stream_as_stereo_pcm() {
        let line = joined(&audio_args(Path::new("/v/a.mkv"), Duration::ZERO));
        assert!(line.contains("-ss 0.000 -i file:/v/a.mkv -map 0:a:0 -vn"));
        assert!(line.ends_with("-ac 2 -ar 48000 -f s16le pipe:1"));
        assert_eq!(input_arg(Path::new("a:b.mp4")), "file:a:b.mp4");
    }
}
