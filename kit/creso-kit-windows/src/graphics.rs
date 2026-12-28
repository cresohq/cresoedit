// Modified for creso-kit; see kit/ORIGIN.md.
#[cfg(feature = "d3d11")]
pub(crate) use gpui_renderer_d3d11::{
    D3D11Renderer as GraphicsRenderer, D3D11Session as GraphicsSession,
};

#[cfg(not(feature = "d3d11"))]
pub(crate) use unavailable::{GraphicsRenderer, GraphicsSession};

#[cfg(not(feature = "d3d11"))]
mod unavailable {
    use std::sync::Arc;

    use anyhow::Result;
    use gpui::{DevicePixels, GpuSpecs, PlatformAtlas, Scene, Size, WindowBackgroundAppearance};
    use windows::Win32::Foundation::HWND;

    #[derive(Clone)]
    pub(crate) enum GraphicsSession {}

    pub(crate) enum GraphicsRenderer {}

    impl GraphicsRenderer {
        #[cfg(feature = "test-support")]
        pub(crate) fn render_to_image(
            &mut self,
            _scene: &Scene,
            _background_appearance: WindowBackgroundAppearance,
        ) -> Result<image::RgbaImage> {
            match *self {}
        }
    }
}
pub(crate) const WINDOWING_REQUIRES_D3D11: &str = "Windows windowing requires the `d3d11` feature";
