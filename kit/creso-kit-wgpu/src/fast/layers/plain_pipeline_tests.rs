//! What the plain pipelines draw must be what the full ones draw, byte for byte.

use gpui::{BorderStyle, Bounds, Corners, Edges, Hsla, Quad, ScaledPixels, Scene, rgba};

use super::tests::{Harness, Paths, background, content, device_size, no_mask, sp};

fn draw_plain_and_full(harness: &mut Harness, scene: &Scene) -> (Vec<u8>, Vec<u8>) {
    let size = device_size(1024, 1024);
    harness.pipelines.full_only = false;
    let plain = harness.render(scene, size, background());
    harness.pipelines.full_only = true;
    let full = harness.render(scene, size, background());
    (plain, full)
}

fn bordered(bounds: Bounds<ScaledPixels>, radius: f32, border: f32, style: BorderStyle) -> Quad {
    Quad {
        bounds,
        content_mask: no_mask(),
        background: Hsla::from(rgba(0x3366cc99)).into(),
        border_color: Hsla::from(rgba(0xffdd00cc)),
        border_style: style,
        corner_radii: Corners::all(ScaledPixels(radius)),
        border_widths: Edges {
            top: ScaledPixels(border),
            right: ScaledPixels(border * 2.),
            bottom: ScaledPixels(border),
            left: ScaledPixels(0.),
        },
        ..Default::default()
    }
}

#[test]
fn plain_pipelines_draw_the_same_pixels() {
    let Some(mut harness) = Harness::new() else {
        eprintln!("skipped: no wgpu adapter");
        return;
    };
    // Every kind of primitive, among them a quad with a gradient, which needs the full pipeline.
    let everything = content(&harness, (0., 0.), no_mask().bounds, Paths::With);
    let mut quads = Scene::default();
    for (index, radius) in [0., 3.5, 20., 45.].into_iter().enumerate() {
        for (row, border) in [0., 1., 7.].into_iter().enumerate() {
            let bounds = sp(
                20.25 + 150. * index as f32,
                30.5 + 130. * row as f32,
                120.,
                90.,
            );
            quads.insert_primitive(bordered(bounds, radius, border, BorderStyle::Solid));
        }
    }
    quads.finish();
    // Quads the plain pipeline cannot draw, in a batch with one it could.
    let mut dashed = Scene::default();
    dashed.insert_primitive(bordered(
        sp(20., 20., 200., 90.),
        12.,
        2.,
        BorderStyle::Dashed,
    ));
    dashed.insert_primitive(bordered(
        sp(20., 220., 200., 90.),
        12.,
        2.,
        BorderStyle::Solid,
    ));
    dashed.finish();

    for (name, scene) in [
        ("everything", &everything),
        ("quads", &quads),
        ("dashed", &dashed),
    ] {
        let (plain, full) = draw_plain_and_full(&mut harness, scene);
        let differing = plain.iter().zip(&full).filter(|(a, b)| a != b).count();
        assert_eq!(differing, 0, "{name}: bytes that differ");
        assert!(
            plain.chunks_exact(4).any(|pixel| pixel != &plain[..4]),
            "{name}: nothing was drawn"
        );
    }
}
