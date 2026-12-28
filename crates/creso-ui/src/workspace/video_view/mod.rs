//! Media tabs: each open video or sound file is its own GPUI entity ([`VideoView`]) that plays
//! the file through [`creso_media`] (the system `ffmpeg`).
//!
//! Nothing starts until the tab is first drawn. Probing and starting the decoder run on the
//! background executor; a playback timer runs only while the video plays (or waits for its
//! first frame) and stops when the tab is paused, hidden, or closed (a sound file keeps
//! playing while hidden, and decodes nothing before Play). Closing the tab drops the
//! player, which ends its processes.

mod controls;
mod ffmpeg_install;
mod render;
mod tabs;
#[cfg(test)]
mod tests;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use creso_kit::{
    App, AppContext as _, Context, Entity, FocusHandle, Focusable, RenderImage, Subscription, Task,
};
use creso_media::{MediaError, MediaInfo, Player, PlayerOptions, VideoFrame};

use controls::VisibilityWatch;
use ffmpeg_install::{FfmpegInstall, FfmpegReady};
pub(crate) use tabs::{VideoTabs, release_retired};

use creso_ui_shared::actions::video_view::{
    VIDEO_CONTEXT, VideoSeekBack, VideoSeekForward, VideoToggleMute, VideoTogglePlay,
};

/// Shortest and longest wait between playback ticks.
const MIN_TICK: Duration = Duration::from_millis(8);
const MAX_TICK: Duration = Duration::from_millis(20);

/// Wait between playback ticks of a file without a picture.
const SOUND_TICK: Duration = Duration::from_millis(100);

/// How long a paused player keeps its processes before it is released (Play restarts it at the
/// same position).
const IDLE_RELEASE: Duration = Duration::from_secs(20);

/// Whether the tab plays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Transport {
    Paused,
    /// Playing, or about to play once the player started.
    Playing,
    /// Paused at the end; Play starts over.
    Ended,
}

/// Lifecycle of the file in the tab.
#[derive(Debug, Clone, PartialEq)]
enum Phase {
    /// Not looked at yet (starts when first drawn).
    Idle,
    Probing,
    Ready(Arc<MediaInfo>),
    Failed(String),
    /// `FFmpeg` is not installed: the tab offers to install it. Leaving this phase drops the
    /// offer, which stops an install it runs.
    MissingFfmpeg(Entity<FfmpegInstall>),
}

/// One video or sound tab.
pub(crate) struct VideoView {
    path: PathBuf,
    focus: FocusHandle,
    phase: Phase,
    autoplay: bool,
    player: Option<Player>,
    /// Bumped for every player start; late starts for an older one are dropped.
    generation: u64,
    image: Option<Arc<RenderImage>>,
    position: Duration,
    transport: Transport,
    muted: bool,
    /// Fraction of the seek bar while it is dragged.
    scrub: Option<f32>,
    /// Left edge and width of the seek bar, from the last paint.
    bar: std::rc::Rc<std::cell::Cell<(f32, f32)>>,
    ticker: Option<Task<()>>,
    visibility: VisibilityWatch,
    /// The current player is starting or has not shown its first frame yet (the timer keeps
    /// running).
    awaiting_frame: bool,
    /// Size and modification time of the file when it was probed.
    stamp: Option<(u64, SystemTime)>,
    /// Ends a paused player after a while, so an idle tab holds no processes.
    release: Option<Task<()>>,
    /// Starts the tab over once `FFmpeg` is installed (only while it is missing).
    ffmpeg_ready: Option<Subscription>,
}

impl Focusable for VideoView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl VideoView {
    pub(crate) fn new(path: PathBuf, autoplay: bool, cx: &Context<'_, Self>) -> Self {
        Self {
            path,
            focus: cx.focus_handle(),
            phase: Phase::Idle,
            autoplay,
            player: None,
            generation: 0,
            image: None,
            position: Duration::ZERO,
            transport: Transport::Paused,
            muted: false,
            scrub: None,
            bar: std::rc::Rc::default(),
            ticker: None,
            visibility: VisibilityWatch::default(),
            awaiting_frame: false,
            stamp: None,
            release: None,
            ffmpeg_ready: None,
        }
    }

    fn playing(&self) -> bool {
        self.transport == Transport::Playing
    }

    const fn info(&self) -> Option<&Arc<MediaInfo>> {
        match &self.phase {
            Phase::Ready(info) => Some(info),
            _ => None,
        }
    }

    fn duration(&self) -> Option<Duration> {
        self.info().and_then(|info| info.duration)
    }

    /// Whether the file has sound but no picture.
    fn sound_only(&self) -> bool {
        self.info().is_some_and(|info| info.video.is_none())
    }

    /// Reads the file's streams in the background (first draw, or after a reload).
    fn start_probe(&mut self, cx: &Context<'_, Self>) {
        if self.phase != Phase::Idle {
            return;
        }
        self.phase = Phase::Probing;
        let path = self.path.clone();
        let generation = self.generation;
        cx.spawn(async move |this, cx| {
            let (result, stamp) = cx
                .background_executor()
                .spawn(async move { (creso_media::probe(&path), creso_media::file_stamp(&path)) })
                .await;
            let _ = this.update(cx, |view, cx| {
                // A reload while probing started over; its own probe follows.
                if view.generation != generation {
                    return;
                }
                view.stamp = stamp;
                match result {
                    Ok(info) => {
                        // The setting is about videos: a sound file waits for Play.
                        let autoplay = view.autoplay && info.video.is_some();
                        view.phase = Phase::Ready(Arc::new(info));
                        view.start_player(Duration::ZERO, autoplay, cx);
                    }
                    Err(err) => view.fail(&err, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The file cannot be played: say why, or offer to install `FFmpeg` when that is what is
    /// missing.
    fn fail(&mut self, err: &MediaError, cx: &mut Context<'_, Self>) {
        self.phase = if err.is_tool_missing() {
            self.ffmpeg_ready = Some(cx.observe_global::<FfmpegReady>(Self::start_over));
            let path = self.path.clone();
            Phase::MissingFfmpeg(cx.new(|cx| FfmpegInstall::new(path, cx)))
        } else {
            Phase::Failed(err.to_string())
        };
        cx.notify();
    }

    /// Replaces the player with one starting at `start` (seeking restarts the decoder).
    fn start_player(&mut self, start: Duration, playing: bool, cx: &Context<'_, Self>) {
        let Some(info) = self.info().cloned() else {
            return;
        };
        self.player = None;
        self.ticker = None;
        self.release = None;
        self.generation += 1;
        self.transport = if playing {
            Transport::Playing
        } else {
            Transport::Paused
        };
        self.position = start;
        // A paused sound file has nothing to show, so it needs no decoder before Play.
        self.awaiting_frame = playing || info.video.is_some();
        if !self.awaiting_frame {
            return;
        }
        let generation = self.generation;
        let options = PlayerOptions {
            start,
            playing,
            muted: self.muted,
        };
        let path = self.path.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { Player::start(&path, &info, options) })
                .await;
            let _ = this.update(cx, |view, cx| {
                if view.generation != generation {
                    return;
                }
                match result {
                    Ok(mut player) => {
                        // Play, pause, or mute may have been pressed while the player started.
                        player.set_muted(view.muted);
                        if view.playing() != player.is_playing() {
                            if view.playing() {
                                player.play();
                            } else {
                                player.pause();
                            }
                        }
                        view.awaiting_frame = player.fps().is_some();
                        view.player = Some(player);
                        view.run_ticker(cx);
                    }
                    Err(err) => view.fail(&err, cx),
                }
            });
        })
        .detach();
    }

    /// Polls the player until it is paused with a picture shown.
    fn run_ticker(&mut self, cx: &Context<'_, Self>) {
        let interval = self.player.as_ref().map_or(MAX_TICK, |player| {
            player.fps().map_or(SOUND_TICK, |fps| {
                Duration::from_secs_f64(0.5 / fps).clamp(MIN_TICK, MAX_TICK)
            })
        });
        self.visibility = VisibilityWatch::default();
        self.ticker = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(interval).await;
                let keep = this
                    .update(cx, |view, cx| {
                        let keep = view.tick(cx);
                        if !keep {
                            // A finished timer must not look alive: `play` starts a new one
                            // only when there is none.
                            view.ticker = None;
                        }
                        keep
                    })
                    .unwrap_or(false);
                if !keep {
                    break;
                }
            }
        }));
    }

    /// One playback step; returns `false` when the timer can stop.
    fn tick(&mut self, cx: &mut Context<'_, Self>) -> bool {
        let Some(player) = self.player.as_mut() else {
            return false;
        };
        let frame = player.take_due_frame();
        let mut changed = frame.is_some();
        if let Some(frame) = frame {
            self.show_frame(frame, cx);
        }
        let playing = self.playing();
        let sound_only = self.sound_only();
        let duration = self.duration();
        let Some(player) = self.player.as_mut() else {
            return false;
        };
        if player.finished() {
            let failure = player.error().map(ToOwned::to_owned);
            self.finish(failure, cx);
            return false;
        }
        if playing {
            let position = player.position();
            if sound_only {
                // No frames redraw the seek bar, so its own movement does.
                changed = controls::bar_moved(self.position, position, duration);
                if changed {
                    self.position = position;
                }
            } else {
                changed |= position.as_secs() != self.position.as_secs();
                self.position = position;
            }
        }
        if changed {
            cx.notify();
        }
        if playing && !sound_only && self.visibility.tick(changed) {
            self.pause(cx);
            return false;
        }
        if !playing && !self.awaiting_frame {
            self.schedule_release(cx);
        }
        playing || self.awaiting_frame
    }

    fn show_frame(&mut self, frame: VideoFrame, cx: &mut App) {
        let VideoFrame {
            position,
            size,
            bgra,
        } = frame;
        let Some(buffer) = image::RgbaImage::from_raw(size.width, size.height, bgra) else {
            return;
        };
        let image = Arc::new(RenderImage::new(vec![image::Frame::new(buffer)]));
        if let Some(old) = self.image.replace(image) {
            tabs::drop_image(old, cx);
        }
        self.position = position;
        self.awaiting_frame = false;
    }

    /// The decoder ran out: the end of the file, or a file it could not decode.
    fn finish(&mut self, failure: Option<String>, cx: &mut Context<'_, Self>) {
        if let Some(reason) = failure.as_deref().filter(|_| self.sound_only()) {
            self.phase = Phase::Failed(tr!(
                "workspace.video_view.this_file_cannot_be_played",
                reason
            ));
        } else if self.image.is_none() && !self.sound_only() {
            let reason = failure.unwrap_or_else(|| {
                String::from(tr!("workspace.video_view.the_video_has_no_frames"))
            });
            self.phase = Phase::Failed(tr!(
                "workspace.video_view.ffmpeg_cannot_play_this_file",
                reason
            ));
        } else {
            self.transport = Transport::Ended;
            if let Some(duration) = self.duration() {
                self.position = self.position.max(duration);
            }
        }
        // Play starts over with a new player; nothing needs to stay alive meanwhile.
        self.player = None;
        self.ticker = None;
        cx.notify();
    }

    /// Releases the paused player after [`IDLE_RELEASE`] unless playback resumes first.
    fn schedule_release(&mut self, cx: &Context<'_, Self>) {
        if self.release.is_some() || self.player.is_none() {
            return;
        }
        self.release = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(IDLE_RELEASE).await;
            let _ = this.update(cx, |view, _| {
                view.release = None;
                if !view.playing() && !view.awaiting_frame {
                    view.player = None;
                    view.ticker = None;
                }
            });
        }));
    }

    pub(crate) fn toggle_play(&mut self, cx: &mut Context<'_, Self>) {
        if self.playing() {
            self.pause(cx);
        } else {
            self.play(cx);
        }
    }

    fn play(&mut self, cx: &mut Context<'_, Self>) {
        if self.transport == Transport::Ended {
            self.start_player(Duration::ZERO, true, cx);
            cx.notify();
            return;
        }
        if self.player.is_none() && !self.awaiting_frame {
            // Released while paused: start again where it stopped.
            self.start_player(self.position, true, cx);
            cx.notify();
            return;
        }
        self.release = None;
        self.transport = Transport::Playing;
        if let Some(player) = self.player.as_mut() {
            player.play();
            if self.ticker.is_none() {
                self.run_ticker(cx);
            }
        }
        cx.notify();
    }

    fn pause(&mut self, cx: &mut Context<'_, Self>) {
        self.transport = Transport::Paused;
        if let Some(player) = self.player.as_mut() {
            player.pause();
            self.position = player.position();
            if !self.awaiting_frame {
                self.ticker = None;
                self.schedule_release(cx);
            }
        }
        cx.notify();
    }

    pub(crate) fn toggle_mute(&mut self, cx: &mut Context<'_, Self>) {
        self.muted = !self.muted;
        if let Some(player) = &self.player {
            player.set_muted(self.muted);
        }
        cx.notify();
    }

    /// Jumps to `position` (clamped to the file), keeping play or pause.
    fn seek(&mut self, position: Duration, cx: &mut Context<'_, Self>) {
        if self.info().is_none() {
            return;
        }
        let position = self.duration().map_or(position, |d| position.min(d));
        let playing = self.playing();
        self.start_player(position, playing, cx);
        cx.notify();
    }

    pub(crate) fn step(&mut self, forward: bool, cx: &mut Context<'_, Self>) {
        let target =
            controls::stepped(self.position, controls::SEEK_STEP, forward, self.duration());
        self.seek(target, cx);
    }

    /// The workspace reloaded the file from disk (it does that for every open file after a
    /// rescan, a checkout, or a pull): start over only when the file really changed.
    pub(crate) fn reload_from_disk(&mut self, cx: &mut Context<'_, Self>) {
        // Without FFmpeg nothing was read from the file, and starting over would stop an install.
        if matches!(self.phase, Phase::Idle | Phase::MissingFfmpeg(_)) {
            return;
        }
        let path = self.path.clone();
        let known = self.stamp;
        cx.spawn(async move |this, cx| {
            let stamp = cx
                .background_executor()
                .spawn(async move { creso_media::file_stamp(&path) })
                .await;
            if stamp.is_some() && stamp == known {
                return;
            }
            let _ = this.update(cx, Self::start_over);
        })
        .detach();
    }

    /// Forgets the file; it is probed again on the next draw.
    fn start_over(&mut self, cx: &mut Context<'_, Self>) {
        self.generation += 1;
        self.player = None;
        self.ticker = None;
        self.release = None;
        self.ffmpeg_ready = None;
        self.awaiting_frame = false;
        self.stamp = None;
        self.transport = Transport::Paused;
        self.position = Duration::ZERO;
        self.phase = Phase::Idle;
        if let Some(old) = self.image.take() {
            tabs::drop_image(old, cx);
        }
        cx.notify();
    }

    pub(crate) const fn set_autoplay(&mut self, autoplay: bool) {
        self.autoplay = autoplay;
    }
}

impl Drop for VideoView {
    fn drop(&mut self) {
        if let Some(image) = self.image.take() {
            tabs::retire_image(image);
        }
    }
}
