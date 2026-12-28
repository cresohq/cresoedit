//! Convenience crate that re-exports GPUI's platform traits and the
//! `current_platform` constructor so consumers don't need `#[cfg]` gating.

pub use gpui::Platform;

use std::rc::Rc;

/// Returns a background executor for the current platform.
pub fn background_executor() -> gpui::BackgroundExecutor {
    current_platform(true)
        .foreground_executor()
        .background_executor()
}

pub fn application() -> gpui::Application {
    gpui::Application::with_platform(current_platform(false))
}

pub fn headless() -> gpui::Application {
    gpui::Application::with_platform(current_platform(true))
}

/// Returns a Linux app that may switch among `allowed_modes`.
///
/// It starts windowed in the process's own environment, or headless if that names no allowed
/// display server. Set another initial mode with [`gpui::Application::with_windowing`], and
/// switch later with [`gpui::App::request_windowing`].
#[cfg(any(target_os = "linux", target_os = "freebsd"))]
pub fn linux(allowed_modes: gpui::WindowingModes) -> gpui::Application {
    gpui::Application::with_platform(gpui_platform_linux::linux_platform(allowed_modes))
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

/// Returns the current platform's [`current_text_system`] for benchmark contexts, built once
/// per thread and shared by every context on it.
#[cfg(feature = "bench-support")]
pub fn bench_text_system() -> std::sync::Arc<dyn gpui::PlatformTextSystem> {
    thread_local! {
        static TEXT_SYSTEM: std::sync::Arc<dyn gpui::PlatformTextSystem> = current_text_system();
    }
    TEXT_SYSTEM.with(|text_system| text_system.clone())
}

/// Returns a new instance of the current platform's real text system, built without a
/// [`Platform`].
///
/// Headless platforms may shape no text, and the macOS platform can only be created on the main
/// thread, so tests and benchmarks that exercise text shaping use this instead of
/// `current_platform(true).text_system()`.
#[cfg(feature = "text-system")]
pub fn current_text_system() -> std::sync::Arc<dyn gpui::PlatformTextSystem> {
    cfg_select! {
        target_os = "linux" => {
            std::sync::Arc::new(gpui_renderer_wgpu::CosmicTextSystem::new("IBM Plex Sans"))
        }
        target_os = "windows" => {
            gpui_platform_windows::text_system().expect("failed to create DirectWriteTextSystem")
        }
        target_os = "macos" => std::sync::Arc::new(gpui_platform_macos::AppleTextSystem::new()),
        _ => current_platform(true).text_system(),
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
