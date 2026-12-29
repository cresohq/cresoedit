//! A frame shown without drawing it must look as if it had been drawn.

use gpui::{
    BorderStyle, Bounds, Corners, Edges, Hsla, Primitive, Quad, ScaledPixels, Scene, Shadow,
    Underline, rgba,
};

use super::*;
use crate::fast::layers::tests::{Harness, device_size, no_mask, quad, sp};

const SIDE: u32 = 64;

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

    fn bounds(&mut self, side: u32) -> Bounds<ScaledPixels> {
        sp(
            self.quarter(SIDE) - 8.,
            self.quarter(SIDE) - 8.,
            1. + self.quarter(side),
            1. + self.quarter(side),
        )
    }

    fn mask(&mut self) -> ContentMask<ScaledPixels> {
        match self.below(4) {
            0 => ContentMask {
                bounds: self.bounds(SIDE),
            },
            _ => no_mask(),
        }
    }

    fn primitive(&mut self) -> Primitive {
        let bounds = self.bounds(24);
        let content_mask = self.mask();
        let color = Hsla::from(rgba(self.below(u32::MAX) | 0x60));
        let radii = Corners::all(ScaledPixels(self.quarter(6)));
        match self.below(3) {
            0 => Shadow {
                order: 0,
                blur_radius: ScaledPixels(4.),
                bounds: bounds.dilate(ScaledPixels(12.)),
                corner_radii: radii,
                content_mask,
                color,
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
                color,
                thickness: ScaledPixels(1.),
                wavy: (self.below(2) == 0).into(),
            }
            .into(),
            _ => Quad {
                order: 0,
                border_style: BorderStyle::Solid,
                bounds,
                content_mask,
                background: color.into(),
                border_color: color,
                corner_radii: radii,
                border_widths: Edges::all(ScaledPixels(self.below(2) as f32)),
            }
            .into(),
        }
    }

    /// Mostly what a text cursor is, sometimes something a layer cannot show.
    fn cursor(&mut self) -> Quad {
        let whole = |numbers: &mut Self| numbers.below(SIDE - 8) as f32;
        let (x, y) = (whole(self), whole(self));
        let mut cursor = quad(
            sp(x, y, 2., 3. + self.below(12) as f32),
            Hsla::from(rgba(self.below(u32::MAX) | 0xff)),
        );
        match self.below(8) {
            0 => cursor.bounds.origin.x.0 += 0.5,
            1 => cursor.background = Hsla::from(rgba(0x40a0_c080)).into(),
            2 => cursor.corner_radii = Corners::all(ScaledPixels(1.)),
            3 => cursor.content_mask = self.mask(),
            _ => {}
        }
        cursor
    }
}

fn window_size(side: u32) -> Size<DevicePixels> {
    device_size(side as i32, side as i32)
}

fn scene(primitives: &[Primitive]) -> Scene {
    let mut scene = Scene::default();
    for primitive in primitives {
        scene.insert_primitive(primitive.clone());
    }
    scene.finish();
    scene
}

/// The step for `scene` in a window that rests since it showed `shown`.
fn step(shown: &Scene, scene: &Scene) -> Step {
    let start = Instant::now();
    let size = window_size(SIDE);
    let mut resting = Resting::default();
    resting.drawn(None, start);
    let Step::Draw(frame) = resting.step(shown, size, 0, start + REST) else {
        panic!("nothing to compare with yet");
    };
    resting.drawn(frame, start);
    resting.step(scene, size, 0, start + REST)
}

fn cursors(shown: &Scene, scene: &Scene) -> Option<Cursors> {
    match step(shown, scene) {
        Step::Show(cursors) => Some(cursors),
        Step::Draw(_) => None,
    }
}

#[test]
fn a_cursor_shown_as_a_layer_makes_the_pixels_of_the_frame() {
    let Some(mut harness) = Harness::new() else {
        return;
    };
    let size = window_size(SIDE);
    let mut numbers = Numbers(0x2545_f491);
    let (mut layers, mut drawn) = (0, 0);
    for case in 0..400 {
        let under: Vec<_> = (0..numbers.below(12))
            .map(|_| numbers.primitive())
            .collect();
        let over: Vec<_> = (0..numbers.below(4)).map(|_| numbers.primitive()).collect();
        let without = [under.clone(), over.clone()].concat();
        let with = [under, vec![numbers.cursor().into()], over].concat();
        let (without, with) = (scene(&without), scene(&with));
        let Some(cursors) = cursors(&without, &with) else {
            drawn += 1;
            continue;
        };
        layers += 1;
        let expected = harness.render(&with, size);
        let mut pixels = harness.render(&without, size);
        for cursor in cursors {
            let mut alone = scene(&[]);
            alone.insert_primitive(quad(cursor.bounds, cursor.color));
            alone.finish();
            let layer = harness.render(&alone, size);
            let inside = |index: usize| {
                let (x, y) = ((index / 4) as u32 % SIDE, (index / 4) as u32 / SIDE);
                let bounds = cursor.bounds;
                (bounds.left().0..bounds.right().0).contains(&(x as f32))
                    && (bounds.top().0..bounds.bottom().0).contains(&(y as f32))
            };
            for (index, (pixel, layer)) in pixels.iter_mut().zip(layer).enumerate() {
                if inside(index) {
                    *pixel = layer;
                }
            }
        }
        assert!(pixels == expected, "case {case} looks different");
    }
    // Both happen, or the test shows nothing.
    assert!(layers > 80 && drawn > 80, "{layers} layers, {drawn} drawn");
}

#[test]
fn only_a_resting_window_compares_frames() {
    let empty = scene(&[]);
    let size = window_size(SIDE);
    let start = Instant::now();
    let mut resting = Resting::default();
    let compares = |resting: &Resting, after: Duration| {
        !matches!(
            resting.step(&empty, size, 0, start + after),
            Step::Draw(None)
        )
    };
    assert!(!compares(&resting, REST), "nothing was drawn yet");
    resting.drawn(None, start);
    assert!(!compares(&resting, REST / 2), "the window is in use");
    assert!(compares(&resting, REST));
}

#[test]
fn a_frame_is_drawn_when_anything_but_a_new_cursor_differs() {
    let line = |y: f32| -> Primitive { quad(sp(0., y, 30., 1.), gpui::red()).into() };
    let cursor = |x: f32| -> Primitive { quad(sp(x, 10., 2., 12.), gpui::blue()).into() };
    let resting = scene(&[line(0.)]);
    let count = |shown: &Scene, new: &[Primitive]| cursors(shown, &scene(new)).map(|all| all.len());

    assert_eq!(count(&resting, &[line(0.)]), Some(0), "the same frame");
    assert_eq!(count(&resting, &[line(0.), cursor(4.)]), Some(1));
    assert_eq!(
        count(&resting, &[line(0.), cursor(4.), cursor(9.)]),
        Some(2)
    );
    assert_eq!(count(&resting, &[line(1.)]), None, "a line that moved");
    assert_eq!(count(&resting, &[]), None, "a line that is gone");
    let many: Vec<_> = (0..=MAX_CURSORS).map(|x| cursor(x as f32 * 4.)).collect();
    assert_eq!(count(&scene(&[]), &many), None, "too many cursors");

    // The same scene, but another size or an atlas place that shows something else.
    let start = Instant::now();
    let mut window = Resting::default();
    window.drawn(None, start);
    let size = window_size(SIDE);
    let Step::Draw(frame) = window.step(&resting, size, 0, start + REST) else {
        panic!("nothing to compare with yet");
    };
    window.drawn(frame, start);
    for (size, freed) in [(window_size(SIDE - 1), 0), (size, 1)] {
        let step = window.step(&resting, size, freed, start + REST);
        assert!(matches!(step, Step::Draw(Some(_))));
    }
    window.reset();
    let step = window.step(&resting, size, 0, start + REST);
    assert!(matches!(step, Step::Draw(Some(_))), "forgotten");
}
