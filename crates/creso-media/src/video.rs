//! The picture half of a [`crate::Player`]: one `ffmpeg` process writing raw frames, read on a
//! thread into a short queue. The queue's size paces the decoder: it waits while frames are not
//! taken (paused playback).

use std::io::{self, Read};
use std::path::Path;
use std::process::{Child, ChildStderr, Stdio};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use tracing::debug;

use crate::MediaError;
use crate::args::{command, video_args};
use crate::geometry::FrameSize;

/// Frames decoded ahead of the clock.
const QUEUE_FRAMES: usize = 3;

/// What the reader thread sends.
#[derive(Debug)]
pub(crate) enum VideoMessage {
    /// One BGRA frame.
    Frame(Vec<u8>),
    /// The process ended before the first frame; carries its last error line.
    Failed(String),
}

/// A running picture decoder.
#[derive(Debug)]
pub(crate) struct VideoDecoder {
    pub(crate) frames: Receiver<VideoMessage>,
    child: Option<Child>,
}

impl VideoDecoder {
    /// Starts decoding `path` from `start`.
    pub(crate) fn spawn(
        path: &Path,
        start: Duration,
        size: FrameSize,
        fps: f64,
    ) -> Result<Self, MediaError> {
        let mut child = command("ffmpeg")
            .args(video_args(path, start, size, fps))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|err| match err.kind() {
                io::ErrorKind::NotFound => MediaError::ToolMissing,
                _ => MediaError::Io(err),
            })?;
        let started = (|| {
            let stdout = child.stdout.take().ok_or_else(|| missing_pipe("stdout"))?;
            let stderr = child.stderr.take().ok_or_else(|| missing_pipe("stderr"))?;
            let last_error = drain_stderr(stderr);
            let (tx, frames) = sync_channel(QUEUE_FRAMES);
            thread::Builder::new()
                .name(String::from("creso-video-frames"))
                .spawn(move || read_frames(stdout, size.bgra_len(), &tx, &last_error))?;
            Ok::<_, MediaError>(frames)
        })();
        let frames = match started {
            Ok(frames) => frames,
            Err(err) => {
                crate::args::reap(child);
                return Err(err);
            }
        };
        Ok(Self {
            frames,
            child: Some(child),
        })
    }
}

fn missing_pipe(name: &str) -> MediaError {
    MediaError::Io(io::Error::other(format!("ffmpeg {name} is not piped")))
}

/// Reads frames until the process ends or the player goes away.
fn read_frames(
    mut stdout: impl Read,
    frame_len: usize,
    tx: &SyncSender<VideoMessage>,
    last_error: &Mutex<Option<String>>,
) {
    let mut sent = 0_u64;
    loop {
        let mut frame = vec![0_u8; frame_len];
        if let Err(err) = stdout.read_exact(&mut frame) {
            debug!(%err, frames = sent, "video decoder finished");
            break;
        }
        if tx.send(VideoMessage::Frame(frame)).is_err() {
            return;
        }
        sent += 1;
    }
    if sent == 0 {
        // Give the stderr reader a moment to see the process's last words.
        thread::sleep(Duration::from_millis(50));
        let reason = last_error
            .lock()
            .ok()
            .and_then(|guard| guard.clone())
            .unwrap_or_else(|| String::from("FFmpeg produced no picture"));
        let _ = tx.send(VideoMessage::Failed(reason));
    }
}

/// Reads `stderr` on its own thread (a full pipe would stall `ffmpeg`), keeping the last line.
pub(crate) fn drain_stderr(stderr: ChildStderr) -> Arc<Mutex<Option<String>>> {
    let last = Arc::new(Mutex::new(None));
    let shared = Arc::clone(&last);
    let spawned = thread::Builder::new()
        .name(String::from("creso-ffmpeg-stderr"))
        .spawn(move || {
            let mut reader = io::BufReader::new(stderr);
            let mut line = String::new();
            loop {
                line.clear();
                match io::BufRead::read_line(&mut reader, &mut line) {
                    Ok(0) | Err(_) => break,
                    Ok(_) if !line.trim().is_empty() => {
                        if let Ok(mut guard) = shared.lock() {
                            *guard = Some(line.trim().to_owned());
                        }
                    }
                    Ok(_) => {}
                }
            }
        });
    if let Err(err) = spawned {
        debug!(%err, "could not read ffmpeg errors");
    }
    last
}

impl Drop for VideoDecoder {
    fn drop(&mut self) {
        if let Some(child) = self.child.take() {
            crate::args::reap(child);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::sync::mpsc::sync_channel;

    use super::{VideoMessage, read_frames};

    #[test]
    fn splits_the_stream_into_whole_frames() {
        let bytes: Vec<u8> = (0..10).collect();
        let (tx, rx) = sync_channel(8);
        read_frames(bytes.as_slice(), 4, &tx, &Mutex::new(None));
        drop(tx);
        let frames: Vec<Vec<u8>> = rx
            .iter()
            .filter_map(|message| match message {
                VideoMessage::Frame(frame) => Some(frame),
                VideoMessage::Failed(_) => None,
            })
            .collect();
        assert_eq!(frames, vec![vec![0, 1, 2, 3], vec![4, 5, 6, 7]]);
    }

    #[test]
    fn reports_the_last_error_when_nothing_decodes() {
        let (tx, rx) = sync_channel(8);
        let error = Mutex::new(Some(String::from("Decoder not found")));
        read_frames([0_u8; 3].as_slice(), 4, &tx, &error);
        assert!(
            matches!(rx.try_recv(), Ok(VideoMessage::Failed(reason)) if reason == "Decoder not found")
        );
    }
}
