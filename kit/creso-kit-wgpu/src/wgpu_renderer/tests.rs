use super::*;
use gpui::{
    BorderStyle, Bounds, ColorSpace, ContentMask, Corners, Edges, Hsla, MonochromeSprite,
    PathCurve, PathPaint, PathTile, Point, PolychromeSprite, Quad, Shadow, Size, SubpixelSprite,
    Underline, linear_color_stop, linear_gradient,
};
#[cfg(target_os = "linux")]
use gpui::{DevicePixels, PlatformHeadlessRenderer, Scene};

#[cfg(target_os = "linux")]
fn device_size(width: i32, height: i32) -> Size<DevicePixels> {
    Size {
        width: DevicePixels(width),
        height: DevicePixels(height),
    }
}

#[cfg(target_os = "linux")]
#[test]
fn headless_renderer_reuses_target_for_same_size() -> anyhow::Result<()> {
    let mut renderer = WgpuHeadlessRenderer::new()?;
    let target_texture = |renderer: &WgpuHeadlessRenderer| {
        renderer
            .render_target
            .as_ref()
            .map(|target| target.texture.clone())
    };

    renderer.render_scene(&Scene::default(), device_size(16, 16))?;
    let first = target_texture(&renderer);
    assert!(first.is_some());

    renderer.render_scene(&Scene::default(), device_size(16, 16))?;
    assert_eq!(target_texture(&renderer), first);

    renderer.render_scene(&Scene::default(), device_size(16, 17))?;
    assert_ne!(target_texture(&renderer), first);
    Ok(())
}

#[test]
fn webgl_record_sizes_match_shader_word_strides() {
    assert_eq!(std::mem::size_of::<Quad>(), 40 * 4);
    assert_eq!(std::mem::size_of::<Shadow>(), 28 * 4);
    assert_eq!(std::mem::size_of::<PathTile>(), 14 * 4);
    assert_eq!(std::mem::size_of::<PathCurve>(), 10 * 4);
    assert_eq!(std::mem::size_of::<PathPaint>(), 28 * 4);
    assert_eq!(std::mem::size_of::<Underline>(), 16 * 4);
    assert_eq!(std::mem::size_of::<MonochromeSprite>(), 28 * 4);
    assert_eq!(std::mem::size_of::<SubpixelSprite>(), 28 * 4);
    assert_eq!(std::mem::size_of::<PolychromeSprite>(), 24 * 4);
}

#[test]
fn webgl_quad_layout_matches_fixed_decoder() {
    let quad = Quad {
        order: 41,
        border_style: BorderStyle::Dashed,
        bounds: Bounds {
            origin: Point {
                x: 1.0.into(),
                y: 2.0.into(),
            },
            size: Size {
                width: 3.0.into(),
                height: 4.0.into(),
            },
        },
        content_mask: ContentMask {
            bounds: Bounds {
                origin: Point {
                    x: 5.0.into(),
                    y: 6.0.into(),
                },
                size: Size {
                    width: 7.0.into(),
                    height: 8.0.into(),
                },
            },
        },
        background: linear_gradient(
            11.0,
            linear_color_stop(
                Hsla {
                    h: 12.0,
                    s: 13.0,
                    l: 14.0,
                    a: 15.0,
                },
                16.0,
            ),
            linear_color_stop(
                Hsla {
                    h: 17.0,
                    s: 18.0,
                    l: 19.0,
                    a: 20.0,
                },
                21.0,
            ),
        )
        .color_space(ColorSpace::Oklab),
        border_color: Hsla {
            h: 22.0,
            s: 23.0,
            l: 24.0,
            a: 25.0,
        },
        corner_radii: Corners {
            top_left: 26.0.into(),
            top_right: 27.0.into(),
            bottom_right: 28.0.into(),
            bottom_left: 29.0.into(),
        },
        border_widths: Edges {
            top: 30.0.into(),
            right: 31.0.into(),
            bottom: 32.0.into(),
            left: 33.0.into(),
        },
    };

    let bytes = unsafe { crate::fast::frame::upload::bytes_of(std::slice::from_ref(&quad)) };
    let words: &[u32] = bytemuck::cast_slice(bytes);
    assert_eq!(
        words,
        &[
            41,
            1,
            1.0_f32.to_bits(),
            2.0_f32.to_bits(),
            3.0_f32.to_bits(),
            4.0_f32.to_bits(),
            5.0_f32.to_bits(),
            6.0_f32.to_bits(),
            7.0_f32.to_bits(),
            8.0_f32.to_bits(),
            1,
            1,
            0,
            0,
            0,
            0,
            11.0_f32.to_bits(),
            12.0_f32.to_bits(),
            13.0_f32.to_bits(),
            14.0_f32.to_bits(),
            15.0_f32.to_bits(),
            16.0_f32.to_bits(),
            17.0_f32.to_bits(),
            18.0_f32.to_bits(),
            19.0_f32.to_bits(),
            20.0_f32.to_bits(),
            21.0_f32.to_bits(),
            0,
            22.0_f32.to_bits(),
            23.0_f32.to_bits(),
            24.0_f32.to_bits(),
            25.0_f32.to_bits(),
            26.0_f32.to_bits(),
            27.0_f32.to_bits(),
            28.0_f32.to_bits(),
            29.0_f32.to_bits(),
            30.0_f32.to_bits(),
            31.0_f32.to_bits(),
            32.0_f32.to_bits(),
            33.0_f32.to_bits(),
        ]
    );
}

#[test]
fn surface_formats_prefer_8_bit_non_srgb_formats() {
    use wgpu::TextureFormat::{Bgra8Unorm, Bgra8UnormSrgb, Rgb10a2Unorm, Rgba8Unorm};

    let chosen = SurfaceFormats::choose(&[Bgra8UnormSrgb, Rgb10a2Unorm, Rgba8Unorm], true);
    assert_eq!(
        chosen,
        Some(SurfaceFormats {
            texture: Rgba8Unorm,
            view: Rgba8Unorm,
        })
    );
    let chosen = SurfaceFormats::choose(&[Bgra8UnormSrgb, Rgb10a2Unorm], true);
    assert_eq!(
        chosen,
        Some(SurfaceFormats {
            texture: Rgb10a2Unorm,
            view: Rgb10a2Unorm,
        })
    );
    let chosen = SurfaceFormats::choose(&[Bgra8Unorm], false);
    assert_eq!(chosen.map(SurfaceFormats::view_formats), Some(Vec::new()));
    assert_eq!(SurfaceFormats::choose(&[], true), None);
}

#[test]
fn surface_formats_draw_to_srgb_only_surfaces_through_a_non_srgb_view() {
    use wgpu::TextureFormat::{Bgra8Unorm, Bgra8UnormSrgb, Rgba8UnormSrgb};

    let chosen = SurfaceFormats::choose(&[Bgra8UnormSrgb, Rgba8UnormSrgb], true);
    let expected = SurfaceFormats {
        texture: Bgra8UnormSrgb,
        view: Bgra8Unorm,
    };
    assert_eq!(chosen, Some(expected));

    let config = wgpu::SurfaceConfiguration {
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        format: expected.texture,
        color_space: wgpu::SurfaceColorSpace::Auto,
        width: 1,
        height: 1,
        present_mode: wgpu::PresentMode::Fifo,
        desired_maximum_frame_latency: 2,
        alpha_mode: wgpu::CompositeAlphaMode::Opaque,
        view_formats: expected.view_formats(),
    };
    assert_eq!(SurfaceFormats::of(&config), expected);

    let chosen = SurfaceFormats::choose(&[Bgra8UnormSrgb], false);
    assert_eq!(
        chosen,
        Some(SurfaceFormats {
            texture: Bgra8UnormSrgb,
            view: Bgra8UnormSrgb,
        })
    );
}
