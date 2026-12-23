use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use super::{AudioWatch, Player, PlayerOptions, frame_position, output_fps};
use crate::probe::probe;

#[test]
fn caps_and_defaults_the_frame_rate() {
    assert!((output_fps(Some(24.0)) - 24.0).abs() < f64::EPSILON);
    assert!((output_fps(Some(240.0)) - 60.0).abs() < f64::EPSILON);
    assert!((output_fps(None) - 30.0).abs() < f64::EPSILON);
    assert!((output_fps(Some(f64::NAN)) - 30.0).abs() < f64::EPSILON);
}

#[test]
fn sound_that_stands_still_while_playing_counts_as_stalled() {
    let start = Instant::now();
    let mut watch = AudioWatch::new(start);
    let later = |ms| start + Duration::from_millis(ms);
    assert!(!watch.stalled(Duration::ZERO, true, later(0)));
    assert!(!watch.stalled(Duration::from_millis(100), true, later(1_000)));
    assert!(!watch.stalled(Duration::from_millis(100), true, later(2_900)));
    assert!(watch.stalled(Duration::from_millis(100), true, later(3_100)));
}

#[test]
fn time_paused_without_polling_does_not_count_as_a_stall() {
    let start = Instant::now();
    let mut watch = AudioWatch::new(start);
    // Opened paused and left alone for a minute: nobody polls while nothing plays.
    assert!(!watch.stalled(Duration::ZERO, false, start));
    let play = start + Duration::from_secs(60);
    assert!(!watch.stalled(Duration::ZERO, true, play));
    assert!(!watch.stalled(Duration::ZERO, true, play + Duration::from_secs(1)));
    // The same after a pause in the middle.
    let resume = play + Duration::from_secs(120);
    assert!(!watch.stalled(Duration::from_secs(1), false, play + Duration::from_secs(2)));
    assert!(!watch.stalled(Duration::from_secs(1), true, resume));
    assert!(watch.stalled(
        Duration::from_secs(1),
        true,
        resume + Duration::from_secs(3)
    ));
}

#[test]
fn places_frames_after_the_start() {
    let start = Duration::from_secs(2);
    assert_eq!(frame_position(start, 0, 25.0), start);
    assert_eq!(frame_position(start, 50, 25.0), Duration::from_secs(4));
}

/// Writes a one-second silent test video with the system `ffmpeg`; `None` without it.
fn test_video(dir: &Path) -> Option<std::path::PathBuf> {
    synthetic_video(&dir.join("clip.mp4"), false)
}

/// Writes a one-second synthetic test pattern to `path` with the system `ffmpeg`, with a tone
/// when `sound` is set; `None` without `ffmpeg`.
fn synthetic_video(path: &Path, sound: bool) -> Option<std::path::PathBuf> {
    try_synthetic_video(path, sound).ok().flatten()
}

/// Like [`synthetic_video`], but an `ffmpeg` that runs and fails is an error, not a skip.
fn try_synthetic_video(
    path: &Path,
    sound: bool,
) -> Result<Option<std::path::PathBuf>, Box<dyn std::error::Error>> {
    let mut command = Command::new("ffmpeg");
    command.args(["-v", "error", "-f", "lavfi", "-i"]);
    command.arg("testsrc=size=64x48:rate=10:duration=1");
    if sound {
        command.args([
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=1",
            "-shortest",
        ]);
    }
    let status = match command
        .args(["-pix_fmt", "yuv420p", "-y"])
        .arg(path)
        .status()
    {
        Ok(status) => status,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err.into()),
    };
    if !status.success() {
        return Err(format!("ffmpeg could not write {}", path.display()).into());
    }
    Ok(Some(path.to_owned()))
}

#[test]
fn plays_files_with_unusual_names_and_sound() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    // A leading `-` and (where names allow it) a `:` must not read as an option or protocol.
    let name = if cfg!(windows) {
        "-clip ä ö 1.mp4"
    } else {
        "-clip: ä ö 1.mp4"
    };
    let Some(path) = try_synthetic_video(&dir.path().join(name), true)? else {
        return Ok(());
    };
    // Windows projects are opened through canonical paths (`\\?\C:\…`).
    let path = std::fs::canonicalize(path)?;
    let info = probe(&path)?;
    assert!(info.has_audio());
    let options = PlayerOptions {
        start: Duration::ZERO,
        playing: true,
        muted: true,
    };
    let mut player = Player::start(&path, &info, options)?;
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut frames = 0;
    while !player.finished() {
        frames += usize::from(player.take_due_frame().is_some());
        assert!(Instant::now() < deadline, "playback did not end");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(frames > 0);
    assert!(player.error().is_none(), "{:?}", player.error());
    Ok(())
}

#[test]
fn plays_a_sound_file_to_its_end() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("tone.wav");
    let tone = Command::new("ffmpeg")
        .args(["-v", "error", "-f", "lavfi", "-i"])
        .args(["sine=frequency=440:duration=1", "-y"])
        .arg(&path)
        .status();
    match tone {
        Ok(status) => assert!(status.success()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(err.into()),
    }
    let info = probe(&path)?;
    assert!(info.video.is_none() && info.has_audio());
    let options = PlayerOptions {
        start: Duration::ZERO,
        playing: true,
        muted: true,
    };
    let mut player = Player::start(&path, &info, options)?;
    assert_eq!(player.fps(), None);
    let deadline = Instant::now() + Duration::from_secs(10);
    while !player.finished() {
        assert!(player.take_due_frame().is_none());
        assert!(Instant::now() < deadline, "playback did not end");
        std::thread::sleep(Duration::from_millis(10));
    }
    // A machine without a sound device (CI) says so instead of pretending to play.
    if player.error().is_none() {
        assert!(player.position() >= Duration::from_millis(990));
    } else {
        assert_eq!(player.error(), Some("no sound output device is available"));
    }
    Ok(())
}

#[test]
fn decodes_a_real_file_when_ffmpeg_is_installed() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let Some(path) = test_video(dir.path()) else {
        return Ok(());
    };
    let info = probe(&path)?;
    let size = info.video.as_ref().map(|video| video.size);
    assert_eq!(size.map(|size| (size.width, size.height)), Some((64, 48)));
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
