//! Pure helpers behind the video tab's controls: seek bar math, key steps, the time label, and
//! the check that pauses a tab nobody sees.

use std::time::Duration;

use creso_media::format_timestamp;

/// How far the arrow keys jump.
pub(crate) const SEEK_STEP: Duration = Duration::from_secs(5);

/// Ticks in a row whose new frame was never drawn before the tab counts as hidden.
const HIDDEN_AFTER_TICKS: u32 = 30;

/// Where on the seek bar `x` falls, from `0.0` (start) to `1.0` (end).
pub(crate) fn bar_fraction(x: f32, bar_left: f32, bar_width: f32) -> f32 {
    if bar_width <= 0.0 || !x.is_finite() {
        return 0.0;
    }
    ((x - bar_left) / bar_width).clamp(0.0, 1.0)
}

/// The position at `fraction` of `duration`.
pub(crate) fn position_at(fraction: f32, duration: Duration) -> Duration {
    duration.mul_f64(f64::from(fraction.clamp(0.0, 1.0)))
}

/// How much of `duration` lies before `position`, from `0.0` to `1.0`.
pub(crate) fn progress(position: Duration, duration: Option<Duration>) -> f32 {
    match duration {
        Some(duration) if !duration.is_zero() => {
            #[expect(
                clippy::cast_possible_truncation,
                reason = "a fraction in 0..=1 fits f32 for drawing"
            )]
            let fraction = (position.as_secs_f64() / duration.as_secs_f64()).clamp(0.0, 1.0) as f32;
            fraction
        }
        _ => 0.0,
    }
}

/// Smallest step of the seek bar worth a redraw, as a fraction of its width.
const BAR_STEP: f32 = 0.002;

/// Whether going from `shown` to `position` changes the time label or visibly moves the bar.
pub(crate) fn bar_moved(shown: Duration, position: Duration, duration: Option<Duration>) -> bool {
    shown.as_secs() != position.as_secs()
        || (progress(position, duration) - progress(shown, duration)).abs() >= BAR_STEP
}

/// `position` moved by `step` forwards or backwards, kept inside the file.
pub(crate) fn stepped(
    position: Duration,
    step: Duration,
    forward: bool,
    duration: Option<Duration>,
) -> Duration {
    if forward {
        let target = position.saturating_add(step);
        duration.map_or(target, |duration| target.min(duration))
    } else {
        position.saturating_sub(step)
    }
}

/// `1:05 / 3:20`, or just the position when the length is unknown.
pub(crate) fn time_label(position: Duration, duration: Option<Duration>) -> String {
    duration.map_or_else(
        || format_timestamp(position),
        |duration| {
            format!(
                "{} / {}",
                format_timestamp(position.min(duration)),
                format_timestamp(duration)
            )
        },
    )
}

/// Notices when frames are handed out but the tab is not drawn (another tab is in front, the
/// pane closed): playback then pauses instead of decoding for nobody.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct VisibilityWatch {
    /// A frame was handed out and the view has not been drawn since.
    waiting: bool,
    unseen_ticks: u32,
}

impl VisibilityWatch {
    /// The view was drawn.
    pub(crate) const fn drawn(&mut self) {
        self.waiting = false;
        self.unseen_ticks = 0;
    }

    /// A playback tick passed; `notified` when it asked for a redraw. Returns `true` once the
    /// tab looks hidden.
    pub(crate) const fn tick(&mut self, notified: bool) -> bool {
        if self.waiting {
            self.unseen_ticks += 1;
        }
        if notified {
            self.waiting = true;
        }
        self.unseen_ticks >= HIDDEN_AFTER_TICKS
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::{
        VisibilityWatch, bar_fraction, bar_moved, position_at, progress, stepped, time_label,
    };

    const fn secs(value: u64) -> Duration {
        Duration::from_secs(value)
    }

    #[test]
    fn maps_the_seek_bar_to_positions() {
        assert!((bar_fraction(150.0, 100.0, 200.0) - 0.25).abs() < f32::EPSILON);
        assert!((bar_fraction(50.0, 100.0, 200.0)).abs() < f32::EPSILON);
        assert!((bar_fraction(400.0, 100.0, 200.0) - 1.0).abs() < f32::EPSILON);
        assert!((bar_fraction(150.0, 100.0, 0.0)).abs() < f32::EPSILON);
        assert_eq!(position_at(0.25, secs(80)), secs(20));
        assert_eq!(position_at(2.0, secs(80)), secs(80));
        assert!((progress(secs(20), Some(secs(80))) - 0.25).abs() < f32::EPSILON);
        assert!((progress(secs(90), Some(secs(80))) - 1.0).abs() < f32::EPSILON);
        assert!(progress(secs(5), None).abs() < f32::EPSILON);
        assert!(progress(secs(5), Some(Duration::ZERO)).abs() < f32::EPSILON);
    }

    #[test]
    fn redraws_only_when_the_bar_or_label_changes() {
        let ms = Duration::from_millis;
        // A short sound moves the bar on every tick, a long one mostly with the label.
        assert!(bar_moved(ms(100), ms(200), Some(secs(2))));
        assert!(!bar_moved(ms(100), ms(200), Some(secs(3_600))));
        assert!(bar_moved(ms(950), ms(1_050), Some(secs(3_600))));
        assert!(!bar_moved(ms(100), ms(900), None));
    }

    #[test]
    fn steps_stay_inside_the_file() {
        assert_eq!(stepped(secs(10), secs(5), true, Some(secs(12))), secs(12));
        assert_eq!(
            stepped(secs(3), secs(5), false, Some(secs(12))),
            Duration::ZERO
        );
        assert_eq!(stepped(secs(3), secs(5), true, None), secs(8));
    }

    #[test]
    fn labels_position_and_length() {
        assert_eq!(time_label(secs(65), Some(secs(200))), "1:05 / 3:20");
        assert_eq!(time_label(secs(250), Some(secs(200))), "3:20 / 3:20");
        assert_eq!(time_label(secs(7), None), "0:07");
    }

    #[test]
    fn pauses_only_when_frames_go_undrawn() {
        let mut watch = VisibilityWatch::default();
        for _ in 0..100 {
            assert!(!watch.tick(true));
            watch.drawn();
        }
        // Ticks without new frames never count.
        for _ in 0..100 {
            assert!(!watch.tick(false));
        }
        let hidden_after = (0..100).position(|_| watch.tick(true));
        assert_eq!(hidden_after, Some(30));
    }
}
