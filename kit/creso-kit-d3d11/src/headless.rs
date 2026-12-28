// Modified for creso-kit; see kit/ORIGIN.md.
use std::sync::Arc;

use anyhow::{Context, Result};
use gpui::{DevicePixels, PlatformAtlas, Scene, Size};
use windows::Win32::Graphics::Direct3D11::D3D11_REQ_TEXTURE2D_U_OR_V_DIMENSION;

use crate::FontRenderingParams;
use crate::directx_devices::DirectXDevices;
use crate::directx_renderer::D3D11Renderer;

/// Headless frames start from opaque black, like the Metal and wgpu headless renderers.
const CLEAR_COLOR: [f32; 4] = [0.0, 0.0, 0.0, 1.0];

/// Renders scenes into an offscreen Direct3D 11 texture, with the same pipelines
/// that draw GPUI windows on Windows.
pub struct D3D11HeadlessRenderer {
    renderer: D3D11Renderer,
}

impl D3D11HeadlessRenderer {
    /// Creates a renderer on the first adapter that supports GPUI's feature level.
    /// Machines without a GPU get the WARP software adapter.
    pub fn new() -> Result<Self> {
        let devices = DirectXDevices::new().context("Creating DirectX devices")?;
        let renderer = D3D11Renderer::new_offscreen(&devices, headless_font_rendering_params())
            .context("Creating headless DirectX renderer")?;
        Ok(Self { renderer })
    }

    fn render(&mut self, scene: &Scene, size: Size<DevicePixels>) -> Result<()> {
        anyhow::ensure!(
            size.width.0 > 0
                && size.height.0 > 0
                && size.width.0 as u32 <= D3D11_REQ_TEXTURE2D_U_OR_V_DIMENSION
                && size.height.0 as u32 <= D3D11_REQ_TEXTURE2D_U_OR_V_DIMENSION,
            "invalid headless render target size: {size:?}"
        );
        self.renderer.try_resize(size)?;
        self.renderer.render(scene, CLEAR_COLOR)?;
        self.renderer.check_device()
    }

    #[cfg(test)]
    fn render_target(&self) -> Option<windows::Win32::Graphics::Direct3D11::ID3D11Texture2D> {
        self.renderer.render_target()
    }
}

/// Fixed text rendering parameters, so output doesn't depend on the machine's
/// ClearType settings. These match the wgpu renderer's defaults.
fn headless_font_rendering_params() -> FontRenderingParams {
    FontRenderingParams {
        gamma_ratios: gpui::get_gamma_correction_ratios(1.8),
        grayscale_enhanced_contrast: 1.0,
        subpixel_enhanced_contrast: 0.5,
        is_bgr: false,
    }
}

impl gpui::PlatformHeadlessRenderer for D3D11HeadlessRenderer {
    fn render_scene_to_image(
        &mut self,
        scene: &Scene,
        size: Size<DevicePixels>,
    ) -> Result<image::RgbaImage> {
        self.render(scene, size)?;
        self.renderer.read_render_target()
    }

    fn render_scene(&mut self, scene: &Scene, size: Size<DevicePixels>) -> Result<()> {
        self.render(scene, size)?;
        // Submit the frame without waiting for it, like presenting a window would.
        self.renderer.flush();
        Ok(())
    }

    fn sprite_atlas(&self) -> Arc<dyn PlatformAtlas> {
        self.renderer.sprite_atlas()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::PlatformHeadlessRenderer;

    fn device_size(width: i32, height: i32) -> Size<DevicePixels> {
        Size {
            width: DevicePixels(width),
            height: DevicePixels(height),
        }
    }

    #[test]
    fn headless_renderer_reuses_target_for_same_size() -> Result<()> {
        let mut renderer = D3D11HeadlessRenderer::new()?;

        renderer.render_scene(&Scene::default(), device_size(16, 16))?;
        let first = renderer.render_target();
        assert!(first.is_some());

        renderer.render_scene(&Scene::default(), device_size(16, 16))?;
        assert_eq!(renderer.render_target(), first);

        renderer.render_scene(&Scene::default(), device_size(16, 17))?;
        assert_ne!(renderer.render_target(), first);
        Ok(())
    }
}
