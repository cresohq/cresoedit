creso_kit::actions!(
    video_view,
    [
        #[derive(Eq)]
        VideoTogglePlay,
        #[derive(Eq)]
        VideoSeekBack,
        #[derive(Eq)]
        VideoSeekForward,
        #[derive(Eq)]
        VideoToggleMute,
    ]
);

/// Key context of a focused video tab.
pub const VIDEO_CONTEXT: &str = "VideoView";
