use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use creso_kit::{AppContext as _, Entity, TestAppContext};
use creso_media::MediaInfo;

use super::{Phase, Transport, VideoView};

/// A tab whose file was read and has sound but no picture.
fn sound_tab(cx: &mut TestAppContext) -> Entity<VideoView> {
    cx.new(|cx| {
        let mut view = VideoView::new(PathBuf::from("song.mp3"), true, cx);
        view.phase = Phase::Ready(Arc::new(MediaInfo {
            duration: Some(Duration::from_secs(60)),
            video: None,
            audio_codec: Some(String::from("mp3")),
        }));
        view
    })
}

/// Opening or seeking a paused sound file starts no decoder and leaves Play usable.
#[creso_kit::test]
fn a_paused_sound_file_decodes_nothing(cx: &mut TestAppContext) {
    let view = sound_tab(cx);
    view.update(cx, |view, cx| {
        view.start_player(Duration::ZERO, false, cx);
        view.seek(Duration::from_secs(90), cx);
        assert_eq!(view.position, Duration::from_secs(60), "kept in the file");
        assert_eq!(view.transport, Transport::Paused);
        assert!(view.player.is_none() && !view.awaiting_frame);
    });
}

/// A sound file has no picture to show at the end, which is not a failure.
#[creso_kit::test]
fn a_sound_file_ends_or_says_why_it_cannot_play(cx: &mut TestAppContext) {
    let view = sound_tab(cx);
    view.update(cx, |view, cx| {
        view.finish(None, cx);
        assert_eq!(view.transport, Transport::Ended);
        assert_eq!(view.position, Duration::from_secs(60));
        view.finish(
            Some(String::from("no sound output device is available")),
            cx,
        );
        assert_eq!(
            view.phase,
            Phase::Failed(String::from(
                "This file cannot be played: no sound output device is available."
            ))
        );
    });
}
