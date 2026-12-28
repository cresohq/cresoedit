//! What a frame changes must cover every pixel that differs from the frame before.

use gpui::{
    BorderStyle, Bounds, Corners, Edges, Hsla, LayerKey, Primitive, Quad, ScaledPixels, Scene,
    Shadow, Underline, rgba,
};

use super::TileCache;
use super::tests::{Harness, background, coord, device_size, no_mask, scene_layers, sp};
use crate::fast::damage::{Damage, DamageTracker, MAX_REGIONS, Region};

const SIDE: u32 = 512;
/// The side of the scenes whose pixels are compared.
const PIXELS: u32 = 256;

/// A small generator of repeatable numbers (xorshift).
struct Numbers(u32);

impl Numbers {
    fn below(&mut self, end: u32) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0 % end
    }

    fn quarter(&mut self, end: u32) -> f32 {
        self.below(end * 4) as f32 / 4.
    }

    fn color(&mut self) -> Hsla {
        Hsla::from(rgba(self.below(u32::MAX) | 0x60))
    }

    fn mask(&mut self) -> gpui::ContentMask<ScaledPixels> {
        if self.below(3) > 0 {
            return no_mask();
        }
        let origin = (self.quarter(150), self.quarter(150));
        gpui::ContentMask {
            bounds: sp(origin.0, origin.1, 100., 100.),
        }
    }

    fn bounds(&mut self) -> Bounds<ScaledPixels> {
        sp(
            self.quarter(PIXELS) - 20.,
            self.quarter(PIXELS) - 20.,
            1. + self.quarter(60),
            1. + self.quarter(60),
        )
    }

    fn primitive(&mut self) -> Primitive {
        let bounds = self.bounds();
        let content_mask = self.mask();
        let radii = Corners::all(ScaledPixels(self.quarter(12)));
        match self.below(4) {
            0 => Shadow {
                order: 0,
                blur_radius: ScaledPixels(4.),
                bounds: bounds.dilate(ScaledPixels(12.)),
                corner_radii: radii,
                content_mask,
                color: self.color(),
                shape_bounds: bounds,
                shape_corner_radii: radii,
                inset: false.into(),
                pad: 0,
            }
            .into(),
            1 => Underline {
                order: 0,
                wave_thickness: ScaledPixels(1.),
                bounds,
                content_mask,
                color: self.color(),
                thickness: ScaledPixels(1.),
                wavy: (self.below(2) == 0).into(),
            }
            .into(),
            _ => Quad {
                bounds,
                content_mask,
                background: self.color().into(),
                border_color: self.color(),
                border_style: BorderStyle::Solid,
                corner_radii: radii,
                border_widths: Edges::all(ScaledPixels(self.quarter(4))),
                ..Default::default()
            }
            .into(),
        }
    }
}

fn scene(primitives: &[Primitive]) -> Scene {
    let mut scene = Scene::default();
    for primitive in primitives {
        scene.insert_primitive(primitive.clone());
    }
    scene.finish();
    scene
}

fn covers(regions: &[Region], x: u32, y: u32) -> bool {
    regions.iter().any(|region| {
        (region.x..region.x + region.w).contains(&x) && (region.y..region.y + region.h).contains(&y)
    })
}

#[test]
fn every_pixel_that_differs_is_in_a_changed_region() {
    let Some(mut harness) = Harness::new() else {
        eprintln!("skipped: no wgpu adapter");
        return;
    };
    let size = device_size(PIXELS as i32, PIXELS as i32);
    let mut numbers = Numbers(0x2f6e_2b1d);
    let mut tracker = DamageTracker::default();
    let mut primitives: Vec<_> = (0..40).map(|_| numbers.primitive()).collect();
    let mut shown = scene(&primitives);
    let mut shown_pixels = harness.render(&shown, size, background());
    tracker.presented(&shown, (PIXELS, PIXELS), 0);
    let mut partial = 0;
    for step in 0..80 {
        for _ in 0..=numbers.below(3) {
            let at = numbers.below(primitives.len() as u32) as usize;
            match numbers.below(4) {
                0 => primitives.insert(at, numbers.primitive()),
                1 => drop(primitives.remove(at)),
                2 => {
                    let other = numbers.below(primitives.len() as u32) as usize;
                    primitives.swap(at, other);
                }
                _ => primitives[at] = numbers.primitive(),
            }
        }
        shown = scene(&primitives);
        let pixels = harness.render(&shown, size, background());
        if let Damage::Regions(regions) =
            tracker.changes(&shown, (PIXELS, PIXELS), 0, |_, _| unreachable!())
        {
            partial += 1;
            assert!(regions.len() <= MAX_REGIONS);
            for (index, (new, old)) in pixels
                .chunks_exact(4)
                .zip(shown_pixels.chunks_exact(4))
                .enumerate()
            {
                let (x, y) = (index as u32 % PIXELS, index as u32 / PIXELS);
                assert!(
                    new == old || covers(&regions, x, y),
                    "step {step}: the pixel at {x}, {y} differs outside {regions:?}"
                );
            }
        }
        tracker.presented(&shown, (PIXELS, PIXELS), 0);
        shown_pixels = pixels;
    }
    assert!(partial > 40, "only {partial} of 80 steps changed a part");
}

fn quads(count: usize) -> Vec<Primitive> {
    (0..count)
        .map(|index| {
            Quad {
                bounds: sp(
                    10. + 20. * (index % 20) as f32,
                    10. + 20. * (index / 20) as f32,
                    8.,
                    8.,
                ),
                content_mask: no_mask(),
                background: Hsla::from(rgba(0x3366ccff)).into(),
                ..Default::default()
            }
            .into()
        })
        .collect()
}

#[test]
fn a_blinking_cursor_changes_its_own_place_only() {
    let mut tracker = DamageTracker::default();
    let mut primitives = quads(200);
    let without = scene(&primitives);
    assert_eq!(
        tracker.changes(&without, (SIDE, SIDE), 3, |_, _| true),
        Damage::Full,
        "the first frame"
    );
    tracker.presented(&without, (SIDE, SIDE), 3);
    let same = tracker.changes(&without, (SIDE, SIDE), 3, |_, _| true);
    assert!(same.is_nothing());

    primitives.insert(
        77,
        Quad {
            bounds: sp(300., 400., 2., 18.),
            content_mask: no_mask(),
            background: Hsla::from(rgba(0xffffffff)).into(),
            ..Default::default()
        }
        .into(),
    );
    let with = scene(&primitives);
    let cursor = Region {
        x: 299,
        y: 399,
        w: 4,
        h: 20,
    };
    assert_eq!(
        tracker
            .changes(&with, (SIDE, SIDE), 3, |_, _| true)
            .regions(),
        [cursor]
    );
    tracker.presented(&with, (SIDE, SIDE), 3);
    assert_eq!(
        tracker
            .changes(&without, (SIDE, SIDE), 3, |_, _| true)
            .regions(),
        [cursor],
        "gone again"
    );
}

#[test]
fn what_cannot_be_compared_changes_everything() {
    let small = scene(&quads(200));
    let mut moved = quads(400);
    for primitive in &mut moved {
        if let Primitive::Quad(quad) = primitive {
            quad.bounds.origin.y.0 += 1.;
        }
    }
    let shown = |scene: &Scene| {
        let mut tracker = DamageTracker::default();
        tracker.presented(scene, (SIDE, SIDE), 3);
        tracker
    };
    let mut reset = shown(&small);
    reset.reset();
    for (name, tracker, scene, size, uploads) in [
        ("another size", shown(&small), &small, (SIDE, SIDE + 1), 3),
        ("a tile uploaded", shown(&small), &small, (SIDE, SIDE), 4),
        ("another surface", reset, &small, (SIDE, SIDE), 3),
        (
            "scrolled",
            shown(&self::scene(&quads(400))),
            &self::scene(&moved),
            (SIDE, SIDE),
            3,
        ),
    ] {
        assert_eq!(
            tracker.changes(scene, size, uploads, |_, _| true),
            Damage::Full,
            "{name}"
        );
    }
}

#[test]
fn a_layer_tile_stays_the_same_until_it_is_rasterized_again() {
    let key = LayerKey(3);
    let (shown, dirty) = (coord(0, 0), coord(1, 0));
    let mut cache = TileCache::default();
    for (name, generation, expected) in [
        ("a new layer", 4, [false, false]),
        ("the same content", 4, [true, true]),
        ("a tile that changed", 5, [true, false]),
        ("a generation missed", 7, [false, false]),
    ] {
        let layers = scene_layers(key, generation, &[dirty]);
        let keeps = [shown, dirty].map(|tile| cache.keeps(&layers, key, tile));
        assert_eq!(keeps, expected, "{name}");
        let planned = cache.begin_frame(&layers, [(key, shown), (key, dirty)].into_iter());
        let rasterized = [shown, dirty].map(|tile| planned.contains(&(0, tile)));
        assert_eq!(rasterized, expected.map(|keeps| !keeps), "{name}");
    }
    cache.clear();
    assert!(!cache.keeps(&scene_layers(key, 7, &[]), key, shown));
}
