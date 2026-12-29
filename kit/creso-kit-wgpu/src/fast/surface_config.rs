// Modified by Longbridge for gpui-fast.
// Modified for creso-kit; see kit/ORIGIN.md.
//! Checked surface configuration.
//!
//! Adapter selection tests the configuration of the first window's surface
//! only. A further surface (another window, an X11 popup or overlay window, a
//! Wayland popup) was configured unchecked: when the driver rejected the
//! configuration, wgpu left the surface unconfigured and panicked on the
//! renderer's first frame with "Surface is not configured for presentation".
//! Configured here, the rejection is an error the platform can handle (the X11
//! popup host then draws popups in the window).

use crate::{
    WgpuRenderer,
    wgpu_renderer::{RendererState, WgpuRendererCore},
};

/// Configures `surface` and returns the error wgpu reports for the
/// configuration. wgpu resolves the error scopes at once.
pub(crate) fn configure(
    surface: &wgpu::Surface<'_>,
    device: &wgpu::Device,
    config: &wgpu::SurfaceConfiguration,
) -> anyhow::Result<()> {
    let validation = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let out_of_memory = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
    surface.configure(device, config);
    let out_of_memory_error = gpui::block_on(out_of_memory.pop());
    if let Some(error) = gpui::block_on(validation.pop()).or(out_of_memory_error) {
        anyhow::bail!("surface configuration failed: {error}");
    }
    Ok(())
}

/// Configures the surface a renderer moves onto
/// ([`WgpuRenderer::replace_surface`]) and makes it the renderer's. When the
/// driver rejects the configuration, the renderer is left without a surface
/// (it draws nothing until it gets another one) and the error is returned.
pub(crate) fn configure_moved(
    renderer: &mut WgpuRenderer,
    surface: wgpu::Surface<'static>,
    mut core: WgpuRendererCore,
) -> anyhow::Result<()> {
    // Shows nothing yet.
    core.fast_frame.damage.reset();
    match configure(&surface, &core.resources.device, &renderer.surface_config) {
        Ok(()) => {
            renderer.state = RendererState::Ready { surface, core };
            Ok(())
        }
        Err(error) => {
            drop(surface);
            renderer.state = RendererState::Unconfigured { core };
            Err(error)
        }
    }
}
