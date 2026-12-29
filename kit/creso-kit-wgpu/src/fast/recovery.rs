//! Going on after an error of the graphics device.
//!
//! An error costs a frame, not the window: the frame is tried again, then without what the caches
//! hold, and then on a new device. A device that does not come back (a driver that was updated, an
//! external graphics card that was unplugged) is asked for at growing intervals, at last also for
//! one that draws in software. If even that fails, [`WgpuRenderer::take_drawing_failure`] tells
//! the window once, and the attempts go on at the longest interval.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use gpui::{DevicePixels, Size};
use raw_window_handle::{HasDisplayHandle, HasWindowHandle};

use crate::wgpu_renderer::{RendererState, create_surface};
use crate::{WgpuContext, WgpuRenderer};

/// The failed frames in a row after which the sprite atlas is filled again.
const CLEAR_CACHES_AFTER: u32 = 3;

/// The failed frames in a row after which the device is given up.
const NEW_DEVICE_AFTER: u32 = 6;

/// How long the driver gets before the first attempt, for example after sleep. It doubles with
/// every attempt.
const FIRST_DELAY: Duration = Duration::from_millis(350);
const LONGEST_DELAY: Duration = Duration::from_secs(5);

/// From this attempt on, about ten seconds after the loss, a device that draws in software will do.
const SOFTWARE_FROM_ATTEMPT: u32 = 5;

/// The good frames after which trouble is over: the next error is logged and recovered from anew.
const FORGET_AFTER: u32 = 120;

thread_local! {
    /// The Vulkan instances of lost devices. NVIDIA's driver crashes in the first frame of a new
    /// instance's swapchain if an older instance was destroyed in the meantime, and other windows
    /// and popups let go of the old one only when they are drawn.
    static RETIRED: RefCell<Vec<wgpu::Instance>> = const { RefCell::new(Vec::new()) };
}

/// What to do about a failed frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Remedy {
    Retry,
    ClearCaches,
    NewDevice,
}

/// The errors of one renderer since it last drew well for a while.
#[derive(Debug, Default)]
pub(crate) struct Trouble {
    /// Failed frames without a good one in between.
    failures: u32,
    /// Good frames since the last failure.
    good: u32,
    logged: bool,
    /// Attempts to get a device since it was lost, and when the next one is due.
    attempts: u32,
    due: Option<Instant>,
    recovery_logged: bool,
    failure: Option<String>,
    reported: bool,
    /// Another renderer draws with the same atlas, so this one must not clear it: the tiles of
    /// the other's scene would be gone.
    pub(crate) shares_atlas: bool,
}

impl Trouble {
    /// Notes a failed frame. Logs only the first one.
    pub(crate) fn frame_failed(&mut self, error: &str) -> Remedy {
        self.good = 0;
        self.failures += 1;
        if !std::mem::replace(&mut self.logged, true) {
            log::error!("GPU error, drawing the frame again: {error}");
        }
        match self.failures {
            CLEAR_CACHES_AFTER if !self.shares_atlas => Remedy::ClearCaches,
            NEW_DEVICE_AFTER.. => {
                self.failures = 0;
                self.report_if_last_resort(error);
                Remedy::NewDevice
            }
            _ => Remedy::Retry,
        }
    }

    pub(crate) fn frame_presented(&mut self) {
        self.failures = 0;
        if !self.logged && self.attempts == 0 {
            return;
        }
        self.good += 1;
        if self.good >= FORGET_AFTER {
            *self = Self {
                shares_atlas: self.shares_atlas,
                ..Self::default()
            };
        }
    }

    /// Whether to try to get a device now. The first call only starts the wait for the driver.
    fn attempt_due(&mut self, now: Instant) -> bool {
        let delay = FIRST_DELAY
            .saturating_mul(1 << self.attempts.min(8))
            .min(LONGEST_DELAY);
        let due = *self.due.get_or_insert(now + delay);
        if now < due {
            return false;
        }
        self.attempts = self.attempts.saturating_add(1);
        self.due = None;
        true
    }

    fn software_allowed(&self) -> bool {
        self.attempts >= SOFTWARE_FROM_ATTEMPT
    }

    fn attempt_failed(&mut self, error: &anyhow::Error) {
        if !std::mem::replace(&mut self.recovery_logged, true) {
            log::warn!("GPU recovery failed, trying again: {error:#}");
        }
        self.report_if_last_resort(&format!("{error:#}"));
    }

    /// Tells the window about `error` if drawing in software did not help either.
    fn report_if_last_resort(&mut self, error: &str) {
        if self.software_allowed() && !std::mem::replace(&mut self.reported, true) {
            log::error!("The window cannot be drawn, still trying: {error}");
            self.failure = Some(error.to_owned());
        }
    }
}

/// `size` as a surface may have it: at least one pixel and at most `max` in each direction.
pub(crate) fn surface_size(size: Size<DevicePixels>, max: u32) -> (u32, u32) {
    let clamp = |length: DevicePixels| {
        let length = u32::try_from(length.0).unwrap_or(0);
        if length > max {
            log::warn!(
                "The surface size {length} exceeds the largest texture, {max}. The content may \
                 not fill the window."
            );
        }
        length.clamp(1, max.max(1))
    };
    (clamp(size.width), clamp(size.height))
}

impl WgpuRenderer {
    /// Reacts to an error of the last frame. Returns whether this frame can still be drawn.
    pub(crate) fn frame_failed(&mut self, error: &str) -> bool {
        let remedy = self.trouble.frame_failed(error);
        if let Some(core) = self.core_mut() {
            core.fast_frame.invalidate_layer_caches();
            core.fast_frame.damage.reset();
        }
        match remedy {
            Remedy::Retry => true,
            Remedy::ClearCaches => {
                self.clear_caches();
                false
            }
            Remedy::NewDevice => {
                // A device that only reports errors is as good as lost. The window that owns the
                // atlas empties it when it gets the new one.
                self.device_errors.lost.store(true, Ordering::Relaxed);
                false
            }
        }
    }

    /// The scene refers to tiles of the atlas, so the window has to build it again.
    fn clear_caches(&mut self) {
        self.atlas.clear();
        if let Some(core) = self.core_mut() {
            core.fast_frame.surface_changed();
        }
        self.needs_redraw = true;
    }

    /// Configures the surface again. If the driver rejects that, the renderer is left without a
    /// surface, and the window makes another one with the next frame.
    pub(crate) fn reconfigure(&mut self) {
        if let Some(core) = self.core_mut() {
            core.fast_frame.surface_changed();
        }
        let RendererState::Ready { surface, core } = &self.state else {
            return;
        };
        let configured = crate::fast::surface_config::configure(
            surface,
            &core.resources.device,
            &self.surface_config,
        );
        if let Err(error) = configured {
            self.unconfigure_surface();
            self.last_surface_error = Some(format!("{error:#}"));
        }
    }

    /// Why nothing can be drawn, once, after no attempt to get a graphics device worked.
    pub fn take_drawing_failure(&mut self) -> Option<String> {
        self.trouble.failure.take()
    }

    /// Goes on with a new device after [`Self::device_lost`]. Returns whether that worked: the
    /// window then has to be drawn anew. Until it does, call this with every frame; it waits
    /// between its attempts by itself.
    ///
    /// The first window to get here makes the device, the others take it over.
    pub fn recover<W>(&mut self, window: &W) -> bool
    where
        W: HasWindowHandle + HasDisplayHandle + std::fmt::Debug + Send + Sync + Clone + 'static,
    {
        let another_recovered = self.context.as_ref().is_some_and(|context| {
            context
                .borrow()
                .as_ref()
                .is_some_and(|context| !context.device_lost())
        });
        let take_over = another_recovered && self.trouble.attempts == 0;
        if !take_over && !self.trouble.attempt_due(Instant::now()) {
            return false;
        }
        let software = self.trouble.software_allowed();
        match self.renew(window, !another_recovered, !software) {
            Ok(()) => {
                log::info!("GPU recovery complete");
                true
            }
            Err(error) => {
                // Also when only this window could not take the device over.
                self.trouble.attempts = self.trouble.attempts.max(1);
                self.trouble.attempt_failed(&error);
                false
            }
        }
    }

    fn renew<W>(
        &mut self,
        window: &W,
        new_device: bool,
        reject_software: bool,
    ) -> anyhow::Result<()>
    where
        W: HasWindowHandle + HasDisplayHandle + std::fmt::Debug + Send + Sync + Clone + 'static,
    {
        let gpu_context =
            Rc::clone(self.context.as_ref().ok_or_else(|| {
                anyhow::anyhow!("the renderer does not share its graphics device")
            })?);
        let config = self.current_config();
        // Lets go of the old device.
        self.state = RendererState::Released;

        let surface = if new_device {
            if let Some(lost) = gpu_context.borrow_mut().take() {
                RETIRED.with_borrow_mut(|retired| retired.push(lost.instance.clone()));
            }
            crate::fast::dynamic_textures::release_lost_device();
            let (surface, context) = WgpuContext::new_with_surface(
                window,
                |instance| create_surface(instance, window),
                &config,
                self.compositor_gpu,
                reject_software,
            )?;
            *gpu_context.borrow_mut() = Some(context);
            Some(surface)
        } else {
            None
        };

        let context_ref = gpu_context.borrow();
        let context = context_ref
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("the new graphics device is gone"))?;
        let surface = match surface {
            Some(surface) => surface,
            None => create_surface(&context.instance, window)?,
        };

        self.atlas.handle_device_lost(context);
        crate::fast::dynamic_textures::handle_device_lost(context);

        let mut renewed = Self::new_internal(
            Some(Rc::clone(&gpu_context)),
            context,
            surface,
            config,
            new_device,
            self.compositor_gpu,
            self.atlas.clone(),
        )?;
        renewed.set_subpixel_layout(self.is_bgr);
        renewed.trouble = std::mem::take(&mut self.trouble);
        *self = renewed;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_that_keep_failing_get_stronger_remedies() {
        let mut trouble = Trouble::default();
        let remedies: Vec<_> = (0..7).map(|_| trouble.frame_failed("error")).collect();
        use Remedy::*;
        assert_eq!(
            remedies,
            [Retry, Retry, ClearCaches, Retry, Retry, NewDevice, Retry]
        );
    }

    #[test]
    fn a_popup_leaves_the_atlas_of_its_window_alone() {
        let mut trouble = Trouble {
            shares_atlas: true,
            ..Trouble::default()
        };
        for round in 0..2 {
            for _ in 0..NEW_DEVICE_AFTER - 1 {
                assert_eq!(trouble.frame_failed("error"), Remedy::Retry, "{round}");
            }
            assert_eq!(trouble.frame_failed("error"), Remedy::NewDevice, "{round}");
            for _ in 0..FORGET_AFTER {
                trouble.frame_presented();
            }
        }
    }

    #[test]
    fn a_good_frame_starts_the_remedies_over_but_does_not_log_again() {
        let mut trouble = Trouble::default();
        for _ in 0..20 {
            assert_eq!(trouble.frame_failed("error"), Remedy::Retry);
            trouble.frame_presented();
            assert!(trouble.logged, "the next error would be logged again");
        }
        for _ in 0..FORGET_AFTER {
            trouble.frame_presented();
        }
        assert!(!trouble.logged, "drew well for a while");
    }

    #[test]
    fn frames_that_fail_on_every_device_are_reported() {
        let mut trouble = Trouble::default();
        let mut now = Instant::now();
        let mut devices = 0;
        while trouble.failure.is_none() && devices < 50 {
            if trouble.frame_failed("error") == Remedy::NewDevice {
                while !trouble.attempt_due(now) {
                    now += Duration::from_secs(1);
                }
                devices += 1;
            }
        }
        assert_eq!(devices, SOFTWARE_FROM_ATTEMPT + 1);
    }

    #[test]
    fn attempts_wait_longer_each_time_and_report_once() {
        let start = Instant::now();
        let mut trouble = Trouble::default();
        let mut attempts = Vec::new();
        let mut reports = Vec::new();
        for ms in (0..40_000).step_by(10) {
            let elapsed = Duration::from_millis(ms);
            if trouble.attempt_due(start + elapsed) {
                attempts.push((ms, trouble.software_allowed()));
                trouble.attempt_failed(&anyhow::anyhow!("no device"));
                reports.extend(trouble.failure.take().map(|_| ms));
            }
        }
        let (times, software): (Vec<_>, Vec<_>) = attempts.into_iter().unzip();
        assert_eq!(times.first(), Some(&350));
        let waits: Vec<_> = times.windows(2).map(|pair| pair[1] - pair[0]).collect();
        assert!(waits.is_sorted(), "{waits:?}");
        assert!(waits.iter().all(|wait| *wait <= 5_010), "{waits:?}");
        assert!(times.len() >= 8, "it stopped trying: {times:?}");
        assert_eq!(software.iter().filter(|allowed| !**allowed).count(), 4);
        assert_eq!(reports, [times[4]], "once, after the software one failed");
    }

    #[test]
    fn a_surface_has_at_least_one_pixel_and_fits_a_texture() {
        let cases = [
            ((800, 600), (800, 600)),
            ((0, 0), (1, 1)),
            ((-5, 20), (1, 20)),
            ((i32::MIN, i32::MAX), (1, 4096)),
        ];
        for ((width, height), expected) in cases {
            let size = Size {
                width: DevicePixels(width),
                height: DevicePixels(height),
            };
            assert_eq!(surface_size(size, 4096), expected, "{width}x{height}");
        }
    }
}
