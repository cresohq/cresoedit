use std::path::Path;
use std::time::Duration;

use super::{VideoStream, parse_probe_output, parse_rate, reason_line};
use crate::MediaError;
use crate::geometry::FrameSize;

fn picture(json: &str) -> Result<VideoStream, MediaError> {
    parse_probe_output(json)?.video.ok_or(MediaError::NoStreams)
}

const MP4: &str = r#"{
  "streams": [
    { "codec_type": "video", "codec_name": "h264", "width": 1280, "height": 720,
      "avg_frame_rate": "30000/1001", "r_frame_rate": "30/1" },
    { "codec_type": "audio", "codec_name": "aac" }
  ],
  "format": { "duration": "12.500000" }
}"#;

#[test]
fn reads_size_rate_duration_and_audio() -> Result<(), MediaError> {
    let info = parse_probe_output(MP4)?;
    let video = picture(MP4)?;
    assert_eq!(
        video.size,
        FrameSize {
            width: 1280,
            height: 720
        }
    );
    assert_eq!(video.codec, "h264");
    assert!(video.fps.is_some_and(|fps| (fps - 29.97).abs() < 0.01));
    assert_eq!(info.duration, Some(Duration::from_millis(12_500)));
    assert_eq!(info.audio_codec.as_deref(), Some("aac"));
    assert!(info.has_audio());
    Ok(())
}

#[test]
fn swaps_sides_of_rotated_videos() -> Result<(), MediaError> {
    let side_data = r#"{"streams":[{"codec_type":"video","width":1920,"height":1080,
        "side_data_list":[{"side_data_type":"Display Matrix","rotation":-90}]}]}"#;
    let tag = r#"{"streams":[{"codec_type":"video","width":1920,"height":1080,
        "tags":{"rotate":"270"}}]}"#;
    let upside_down = r#"{"streams":[{"codec_type":"video","width":1920,"height":1080,
        "tags":{"rotate":"180"}}]}"#;
    assert_eq!(picture(side_data)?.size.width, 1080);
    assert_eq!(picture(tag)?.size.width, 1080);
    assert_eq!(picture(upside_down)?.size.width, 1920);
    Ok(())
}

#[test]
fn skips_cover_images_and_handles_silent_files() -> Result<(), MediaError> {
    let json = r#"{"streams":[
        {"codec_type":"video","codec_name":"mjpeg","width":500,"height":500,
         "disposition":{"attached_pic":1}},
        {"codec_type":"video","codec_name":"vp9","width":640,"height":480,
         "avg_frame_rate":"0/0","r_frame_rate":"25/1","duration":"3.0"}
    ]}"#;
    let info = parse_probe_output(json)?;
    let video = picture(json)?;
    assert_eq!(video.codec, "vp9");
    assert_eq!(video.fps, Some(25.0));
    assert_eq!(info.duration, Some(Duration::from_secs(3)));
    assert!(!info.has_audio());
    Ok(())
}

#[test]
fn sound_files_have_no_picture_even_with_a_cover() -> Result<(), MediaError> {
    let song = r#"{"streams":[
        {"codec_type":"audio","codec_name":"mp3","duration":"200.5"},
        {"codec_type":"video","codec_name":"mjpeg","width":500,"height":500,
         "disposition":{"attached_pic":1}}
    ]}"#;
    let info = parse_probe_output(song)?;
    assert_eq!(info.video, None);
    assert_eq!(info.audio_codec.as_deref(), Some("mp3"));
    assert_eq!(info.duration, Some(Duration::from_millis(200_500)));
    Ok(())
}

#[test]
fn rejects_files_without_picture_and_sound() {
    let cover_only = r#"{"streams":[{"codec_type":"video","width":1,"height":1,
        "disposition":{"attached_pic":1}}]}"#;
    for json in [cover_only, "{}"] {
        assert!(matches!(
            parse_probe_output(json),
            Err(MediaError::NoStreams)
        ));
    }
    assert!(matches!(
        parse_probe_output("not json"),
        Err(MediaError::Unreadable(_))
    ));
}

#[test]
fn parses_rates_and_error_reasons() {
    assert_eq!(parse_rate("25/1"), Some(25.0));
    assert_eq!(parse_rate("24"), Some(24.0));
    assert_eq!(parse_rate("0/0"), None);
    assert_eq!(parse_rate("x/1"), None);
    assert_eq!(
        reason_line(
            "[mov] something\nInvalid data found when processing input\n\n",
            Path::new("a.mp4")
        ),
        "Invalid data found when processing input"
    );
    assert_eq!(reason_line("", Path::new("a.mp4")), "unknown error");
}

#[test]
fn error_reasons_leave_out_the_input_path() {
    for path in [r"\\?\C:\Übung\a: b.mp4", "/v/a b.mp4"] {
        let line = format!("file:{path}: Invalid data found when processing input");
        assert_eq!(
            reason_line(&line, Path::new(path)),
            "Invalid data found when processing input"
        );
    }
}

#[test]
fn widens_non_square_pixels() -> Result<(), MediaError> {
    let anamorphic = r#"{"streams":[{"codec_type":"video","width":1440,"height":1080,
        "sample_aspect_ratio":"4:3"}]}"#;
    let unknown = r#"{"streams":[{"codec_type":"video","width":720,"height":576,
        "sample_aspect_ratio":"0:1"}]}"#;
    assert_eq!(picture(anamorphic)?.size.width, 1920);
    assert_eq!(picture(unknown)?.size.width, 720);
    Ok(())
}
