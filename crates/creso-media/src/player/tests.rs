use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use super::{Player, PlayerOptions, frame_position, output_fps};
use crate::probe::probe;

#[test]
fn caps_and_defaults_the_frame_rate() {
    assert!((output_fps(Some(24.0)) - 24.0).abs() < f64::EPSILON);
    assert!((output_fps(Some(240.0)) - 60.0).abs() < f64::EPSILON);
    assert!((output_fps(None) - 30.0).abs() < f64::EPSILON);
    assert!((output_fps(Some(f64::NAN)) - 30.0).abs() < f64::EPSILON);
}

#[test]
fn places_frames_after_the_start() {
    let start = Duration::from_secs(2);
    assert_eq!(frame_position(start, 0, 25.0), start);
    assert_eq!(frame_position(start, 50, 25.0), Duration::from_secs(4));
}

/// Writes a one-second silent test video with the system `ffmpeg`; `None` without it.
fn test_video(dir: &Path) -> Option<std::path::PathBuf> {
    let path = dir.join("clip.mp4");
    let status = Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "testsrc=size=64x48:rate=10:duration=1",
        ])
        .args(["-pix_fmt", "yuv420p", "-y"])
        .arg(&path)
        .status()
        .ok()?;
    status.success().then_some(path)
}

#[test]
fn decodes_a_real_file_when_ffmpeg_is_installed() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let Some(path) = test_video(dir.path()) else {
        return Ok(());
    };
    let info = probe(&path)?;
    assert_eq!((info.video.size.width, info.video.size.height), (64, 48));
    assert!(!info.has_audio());

    let options = PlayerOptions {
        start: Duration::ZERO,
        playing: false,
        muted: true,
    };
    let mut player = Player::start(&path, &info, options)?;
    let deadline = Instant::now() + Duration::from_secs(10);
    let first = loop {
        if let Some(frame) = player.take_due_frame() {
            break frame;
        }
        assert!(Instant::now() < deadline, "no first frame");
        std::thread::sleep(Duration::from_millis(10));
    };
    assert_eq!(first.position, Duration::ZERO);
    assert_eq!(first.bgra.len(), 64 * 48 * 4);
    // Paused: the clock stands still and no later frame becomes due.
    std::thread::sleep(Duration::from_millis(150));
    assert_eq!(player.position(), Duration::ZERO);
    assert!(player.take_due_frame().is_none());

    player.play();
    while !player.finished() {
        let _ = player.take_due_frame();
        assert!(Instant::now() < deadline, "playback did not end");
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(player.position() >= Duration::from_millis(800));
    assert!(player.error().is_none());
    Ok(())
}
