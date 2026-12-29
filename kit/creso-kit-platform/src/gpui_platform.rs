// Modified for creso-kit; see kit/ORIGIN.md.
//! Convenience crate that re-exports GPUI's platform traits and the
//! `current_platform` constructor so consumers don't need `#[cfg]` gating.

pub use gpui::Platform;

use std::rc::Rc;

pub fn application() -> gpui::Application {
    gpui::Application::with_platform(current_platform(false))
}

/// Returns the default [`Platform`] for the current OS.
pub fn current_platform(headless: bool) -> Rc<dyn Platform> {
    cfg_select! {
        target_os = "macos" => Rc::new(gpui_platform_macos::MacPlatform::new(headless)),
        target_os = "windows" => Rc::new(
            gpui_platform_windows::WindowsPlatform::new(headless)
                .expect("failed to initialize Windows platform"),
        ),
        any(target_os = "linux", target_os = "freebsd") => {
            gpui_platform_linux::current_platform(headless)
        }
    }
}

/// Returns a new [`HeadlessRenderer`] for the current platform, if available.
#[cfg(feature = "headless-renderer")]
pub fn current_headless_renderer() -> anyhow::Result<Option<Box<dyn gpui::PlatformHeadlessRenderer>>>
{
    cfg_select! {
        target_os = "macos" => Ok(Some(Box::new(
            gpui_platform_macos::metal_renderer::MetalHeadlessRenderer::new()?,
        ))),
        target_os = "linux" => Ok(Some(Box::new(gpui_renderer_wgpu::WgpuHeadlessRenderer::new()?))),
        target_os = "windows" => Ok(Some(Box::new(
            gpui_platform_windows::D3D11HeadlessRenderer::new()?,
        ))),
        _ => Ok(None),
    }
}

/// Keeps the system from slowing down this process while no window is visible (App Nap on macOS),
/// until the guard is dropped. The computer may still go to sleep. The guard does nothing where
/// the system does not slow down such programs.
pub fn prevent_app_nap(reason: &str) -> gpui::ActivityGuard {
    cfg_select! {
        target_os = "macos" => gpui_platform_macos::prevent_app_nap(reason),
        _ => {
            _ = reason;
            gpui::ActivityGuard::new(|| {})
        }
    }
}

/// Posts a notification of an app bundle from a program without a running application (macOS).
/// A click starts the application, which hears it like the click on a notification of its own.
/// Blocks, also while the system asks whether the app may show notifications.
#[cfg(target_os = "macos")]
pub use gpui_platform_macos::{post_system_notification, withdraw_system_notification};
