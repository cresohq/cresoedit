// Modified by Longbridge for gpui-fast.
// Modified for creso-kit; see kit/ORIGIN.md.
//! Renderers for the popups of a window that are drawn on surfaces of their
//! own (`fast::popup_host` in `gpui-fast-linux`), created here from the
//! window's renderer so the two share a device and a sprite atlas.

use crate::fast::instance_sizing::INITIAL_CAPACITY;
use crate::wgpu_renderer::{RendererState, create_surface};
use crate::{WgpuRenderer, WgpuSurfaceConfig};
use raw_window_handle::{HasDisplayHandle, HasWindowHandle};
use std::rc::Rc;

impl WgpuRenderer {
    /// Creates a renderer for another surface of the same window. It shares
    /// this renderer's device and sprite atlas, so atlas tiles rasterized for
    /// the window are valid on every surface.
    pub fn new_sharing_atlas<W>(
        &self,
        window: &W,
        config: WgpuSurfaceConfig,
    ) -> anyhow::Result<Self>
    where
        W: HasWindowHandle + HasDisplayHandle,
    {
        let gpu_context = self
            .context
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("renderer has no shared GPU context"))?;
        let context_ref = gpu_context.borrow();
        let context = context_ref
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("GPU context is not initialized"))?;
        let surface = create_surface(&context.instance, window)?;
        context.check_compatible_with_surface(&surface)?;
        let mut renderer = Self::new_internal(
            Some(Rc::clone(gpu_context)),
            context,
            surface,
            config,
            false,
            self.compositor_gpu,
            self.atlas.clone(),
        )?;
        renderer.set_subpixel_layout(self.is_bgr);
        renderer.trouble.shares_atlas = true;
        Ok(renderer)
    }

    /// Moves this renderer onto another surface of the same GPU context,
    /// keeping its pipelines and sprite atlas, which are much slower to create
    /// than a surface.
    pub fn replace_surface_sharing_context<W>(
        &mut self,
        window: &W,
        config: WgpuSurfaceConfig,
    ) -> anyhow::Result<()>
    where
        W: HasWindowHandle + HasDisplayHandle,
    {
        let gpu_context = Rc::clone(
            self.context
                .as_ref()
                .ok_or_else(|| anyhow::anyhow!("renderer has no shared GPU context"))?,
        );
        let context_ref = gpu_context.borrow();
        let context = context_ref
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("GPU context is not initialized"))?;
        self.replace_surface(window, config, &context.instance)
    }

    /// Mark the surface as unconfigured so rendering is skipped until a new
    /// surface is provided via [`replace_surface`](Self::replace_surface).
    ///
    /// This does **not** drop the renderer — the device, queue, atlas, and
    /// pipelines stay alive.  Use this when the native window is destroyed
    /// but you intend to re-create the surface later without losing cached
    /// atlas textures.
    pub fn unconfigure_surface(&mut self) {
        self.state = match std::mem::replace(&mut self.state, RendererState::Released) {
            RendererState::Ready { core, surface } => {
                drop(surface);
                RendererState::Unconfigured { core }
            }
            state @ (RendererState::Unconfigured { .. } | RendererState::Released) => state,
        };
    }

    /// Releases the window's images and what else the next frame makes again, for a window
    /// nobody sees. [`Self::restore_hidden`] makes a surface again.
    pub fn release_hidden(&mut self) {
        self.unconfigure_surface();
        let Some(core) = self.core_mut() else {
            return;
        };
        core.fast_frame.depth = Default::default();
        core.resize_instance_data(INITIAL_CAPACITY);
        // Also has the device free what is not in use any more.
        self.release_scroll_layers();
    }

    /// Whether the window has no surface: [`Self::release_hidden`] took it, or the driver
    /// rejected its configuration.
    pub fn is_hidden(&self) -> bool {
        matches!(self.state, RendererState::Unconfigured { .. })
    }

    /// Makes the surface of `window` again as it was before [`Self::release_hidden`], at the
    /// size it has now. Returns whether that worked; if not, the next frame tries again.
    pub fn restore_hidden<W>(&mut self, window: &W) -> bool
    where
        W: HasWindowHandle + HasDisplayHandle,
    {
        let restored = self.replace_surface_sharing_context(window, self.current_config());
        if let Err(error) = &restored {
            self.frame_failed(&format!("the surface could not be made: {error:#}"));
        }
        restored.is_ok()
    }

    /// The configuration of the surface, to make another one like it.
    pub(crate) fn current_config(&self) -> WgpuSurfaceConfig {
        WgpuSurfaceConfig {
            size: gpui::size(
                gpui::DevicePixels(self.surface_config.width as i32),
                gpui::DevicePixels(self.surface_config.height as i32),
            ),
            // On X11 an opaque window has another mode than `Opaque`.
            transparent: self.surface_config.alpha_mode != self.opaque_alpha_mode,
            preferred_present_mode: Some(self.surface_config.present_mode),
        }
    }
}

/// Falls back to `Fifo` when the surface a renderer moves onto does not
/// support the present mode it was asked for, as [`WgpuRenderer::new`] does
/// for a fresh surface. A reused renderer otherwise asks a new surface for a
/// mode it may not offer (e.g. `Mailbox` on a Wayland popup that only offers
/// `Fifo`), and the next frame panics with "Surface is not configured for
/// presentation" (gpui-kit#4788).
pub(crate) fn clamp_present_mode(renderer: &mut WgpuRenderer, surface: &wgpu::Surface<'static>) {
    let mode = renderer.surface_config.present_mode;
    let supported = {
        let Some(context) = renderer.context.as_ref() else {
            return;
        };
        let Ok(context_ref) = context.try_borrow() else {
            return;
        };
        let Some(context) = context_ref.as_ref() else {
            return;
        };
        surface.get_capabilities(&context.adapter).present_modes
    };
    renderer.surface_config.present_mode = supported_present_mode(Some(mode), &supported);
}

/// Returns `preferred` when the surface supports it, else `Fifo`, which every
/// surface supports.
fn supported_present_mode(
    preferred: Option<wgpu::PresentMode>,
    supported: &[wgpu::PresentMode],
) -> wgpu::PresentMode {
    preferred
        .filter(|mode| supported.contains(mode))
        .unwrap_or(wgpu::PresentMode::Fifo)
}

#[cfg(test)]
mod present_mode_tests {
    use super::supported_present_mode;
    use wgpu::PresentMode;

    #[test]
    fn falls_back_to_fifo_when_preferred_mode_is_unsupported() {
        // A Wayland popup surface on Mesa/AMD that only offers Fifo (gpui-kit#4788).
        assert_eq!(
            supported_present_mode(Some(PresentMode::Mailbox), &[PresentMode::Fifo]),
            PresentMode::Fifo
        );
        assert_eq!(
            supported_present_mode(None, &[PresentMode::Mailbox]),
            PresentMode::Fifo
        );
    }

    #[test]
    fn keeps_preferred_mode_when_supported() {
        assert_eq!(
            supported_present_mode(
                Some(PresentMode::Mailbox),
                &[PresentMode::Fifo, PresentMode::Mailbox]
            ),
            PresentMode::Mailbox
        );
    }
}
