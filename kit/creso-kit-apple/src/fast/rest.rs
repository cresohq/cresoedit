//! Drawing nothing while a window rests, though its text cursor blinks.
//!
//! The graphics driver of macOS gives a program about 110 MB for its command buffers and takes
//! them back about a second after the last one completed. A cursor that blinks twice a second
//! kept them forever. So once a window rests, its frame is drawn without the cursor and
//! remembered. A later frame that is the same is not drawn, and one that only adds a cursor
//! shows a small layer in its place (see [`super::cursor_layers`]).
//!
//! Frames that follow each other quickly, as while typing or scrolling, are neither compared nor
//! remembered: that costs them nothing.

use std::hash::{DefaultHasher, Hash as _, Hasher as _};
use std::time::{Duration, Instant};

use gpui::{
    Bounds, ContentMask, DevicePixels, DynamicTextureId, Hsla, PaintedPath, PolychromeSprite, Quad,
    ScaledPixels, Scene, Size,
};
use smallvec::SmallVec;

use super::{cursor_layers, rounded_clip};
use crate::metal_renderer::MetalRenderer;

/// A window rests when its last frame was drawn this long ago. Less than a cursor's blink.
const REST: Duration = Duration::from_millis(250);

/// The most cursors shown as layers. An editor with more of them draws its frames.
const MAX_CURSORS: usize = 8;

/// A rectangle of one opaque color that nothing covers, in whole device pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Cursor {
    pub(crate) bounds: Bounds<ScaledPixels>,
    pub(crate) color: Hsla,
}

pub(crate) type Cursors = SmallVec<[Cursor; 1]>;

/// The frame a resting window shows.
#[derive(Default)]
pub(crate) struct Resting {
    drawn_at: Option<Instant>,
    frame: Option<Frame>,
}

/// What to do with a frame.
pub(crate) enum Step {
    /// Draw it, and pass this to [`Resting::drawn`] once it was.
    Draw(Option<Frame>),
    /// The window shows it already, but for these cursors.
    Show(Cursors),
}

impl Resting {
    /// Forgets the frame: the window shows something else, or may.
    pub(crate) fn reset(&mut self) {
        self.frame = None;
    }

    /// Whether `scene` has to be drawn. `freed` counts the places the atlas gave to new images:
    /// a sprite that is still the same may show another one then.
    pub(crate) fn step(
        &self,
        scene: &Scene,
        size: Size<DevicePixels>,
        freed: u64,
        now: Instant,
    ) -> Step {
        let rests = |at| now.saturating_duration_since(at) >= REST;
        if !self.drawn_at.is_some_and(rests) {
            return Step::Draw(None);
        }
        let Some(parts) = parts(scene) else {
            return Step::Draw(None);
        };
        let frame = Frame::new(&parts, size, freed);
        match &self.frame {
            Some(shown) => shown
                .cursors_added(&frame, &parts)
                .map_or_else(|| Step::Draw(Some(frame)), Step::Show),
            None => Step::Draw(Some(frame)),
        }
    }

    pub(crate) fn drawn(&mut self, frame: Option<Frame>, now: Instant) {
        self.drawn_at = Some(now);
        self.frame = frame;
    }
}

impl MetalRenderer {
    /// None if the window shows `scene` now without drawing it. Otherwise what to note of it once
    /// it is drawn.
    pub(crate) fn frame_to_draw(&mut self, scene: &Scene) -> Option<Option<Frame>> {
        // Such a frame belongs to a change of the window, or the last one never got to it.
        if self.presents_with_transaction() || self.fast_missed_present() {
            return Some(None);
        }
        let size = self.layer.as_ref()?.drawableSize();
        let size = gpui::size(
            DevicePixels(size.width as i32),
            DevicePixels(size.height as i32),
        );
        let step = self
            .resting
            .step(scene, size, self.sprite_atlas.freed(), Instant::now());
        match step {
            Step::Draw(frame) => {
                if frame.is_none() {
                    self.cursor_layers.clear();
                }
                Some(frame)
            }
            Step::Show(cursors) => match cursor_layers::show(self, &cursors) {
                Ok(()) => None,
                Err(error) => {
                    log::error!("failed to show the text cursor in a layer: {error:#}");
                    self.cursor_layers.clear();
                    Some(None)
                }
            },
        }
    }
}

/// A scene, or the content of a rounded clip in it.
struct Part<'a> {
    scene: &'a Scene,
    /// The clip's part and its sprite there.
    clip: Option<(usize, &'a PolychromeSprite)>,
}

/// `scene` and all clips in it. None if it shows textures whose content is not known here.
fn parts(scene: &Scene) -> Option<Vec<Part<'_>>> {
    let mut parts = vec![Part { scene, clip: None }];
    let mut index = 0;
    while let Some(scene) = parts.get(index).map(|part| part.scene) {
        for sprite in &scene.polychrome_sprites {
            let texture = sprite.tile.texture_id;
            if let Some(group) = rounded_clip::group(scene, texture) {
                parts.push(Part {
                    scene: group.content.scene()?,
                    clip: Some((index, sprite)),
                });
            } else if DynamicTextureId::from_atlas_texture_id(texture).is_some() {
                return None;
            }
        }
        index += 1;
    }
    Some(parts)
}

/// What is remembered of a frame to compare the next one with.
pub(crate) struct Frame {
    size: Size<DevicePixels>,
    freed: u64,
    /// Of everything but the quads and paths.
    hash: u64,
    /// The quads and paths of each part.
    parts: Vec<(Vec<Quad>, Vec<PaintedPath>)>,
}

impl Frame {
    fn new(parts: &[Part], size: Size<DevicePixels>, freed: u64) -> Self {
        let mut hasher = DefaultHasher::new();
        for Part { scene, clip } in parts {
            clip.map(|(part, _)| part).hash(&mut hasher);
            hash_primitives(&scene.shadows, &mut hasher);
            hash_primitives(&scene.underlines, &mut hasher);
            hash_primitives(&scene.monochrome_sprites, &mut hasher);
            hash_primitives(&scene.subpixel_sprites, &mut hasher);
            hash_primitives(&scene.polychrome_sprites, &mut hasher);
            for layer in &scene.layers.frames {
                (layer.key.0, layer.tile_size).hash(&mut hasher);
                let color = layer.background;
                for channel in [color.r, color.g, color.b, color.a] {
                    channel.to_bits().hash(&mut hasher);
                }
                // The content of a clip is a part of its own.
                if layer.tile_size != 0 {
                    layer.generation.hash(&mut hasher);
                }
            }
        }
        Self {
            size,
            freed,
            hash: hasher.finish(),
            parts: parts
                .iter()
                .map(|part| (part.scene.quads.clone(), part.scene.paths.clone()))
                .collect(),
        }
    }

    /// The cursors `new` shows and this frame does not. None if anything else differs.
    fn cursors_added(&self, new: &Self, new_parts: &[Part]) -> Option<Cursors> {
        if (self.size, self.freed, self.hash) != (new.size, new.freed, new.hash)
            || self.parts.len() != new.parts.len()
        {
            return None;
        }
        let mut cursors = Cursors::new();
        for (index, ((old_quads, old_paths), (quads, paths))) in
            self.parts.iter().zip(&new.parts).enumerate()
        {
            let same = |(old, new): (&PaintedPath, &PaintedPath)| old.draws_the_same(new);
            if old_paths.len() != paths.len() || !old_paths.iter().zip(paths).all(same) {
                return None;
            }
            let mut old_quads = old_quads.iter().peekable();
            for quad in quads {
                if old_quads
                    .next_if(|old| bytes_of(*old) == bytes_of(quad))
                    .is_none()
                {
                    if cursors.len() == MAX_CURSORS {
                        return None;
                    }
                    cursors.push(cursor(quad, index, new_parts)?);
                }
            }
            if old_quads.next().is_some() {
                return None;
            }
        }
        Some(cursors)
    }
}

/// `quad` of a part as a cursor, if a layer above the window looks the same.
fn cursor(quad: &Quad, part: usize, parts: &[Part]) -> Option<Cursor> {
    let color = quad.background.as_solid().filter(Hsla::is_opaque)?;
    let radii = quad.corner_radii;
    let borders = quad.border_widths;
    let plain = [
        radii.top_left,
        radii.top_right,
        radii.bottom_left,
        radii.bottom_right,
        borders.top,
        borders.right,
        borders.bottom,
        borders.left,
    ];
    let bounds = quad.bounds.intersect(&quad.content_mask.bounds);
    let edges = [bounds.left(), bounds.top(), bounds.right(), bounds.bottom()];
    if plain.iter().any(|width| width.0 != 0.)
        || edges.iter().any(|edge| edge.0.fract() != 0.)
        || bounds.is_empty()
    {
        return None;
    }
    let mut at = parts.get(part)?;
    let mut order = quad.order;
    loop {
        if covered(at.scene, &bounds, order, quad) {
            return None;
        }
        let Some((outer, sprite)) = at.clip else {
            return Some(Cursor { bounds, color });
        };
        // Neither cut off by the clip nor in one of its round corners.
        let corners = sprite.corner_radii;
        let radius = [
            corners.top_left,
            corners.top_right,
            corners.bottom_left,
            corners.bottom_right,
        ]
        .iter()
        .fold(0f32, |most, radius| most.max(radius.0));
        let clip = sprite.bounds.intersect(&sprite.content_mask.bounds);
        let inside = |inset_x: f32, inset_y: f32| {
            bounds.left().0 >= clip.left().0 + inset_x
                && bounds.right().0 <= clip.right().0 - inset_x
                && bounds.top().0 >= clip.top().0 + inset_y
                && bounds.bottom().0 <= clip.bottom().0 - inset_y
        };
        if !(inside(radius, 0.) || inside(0., radius)) {
            return None;
        }
        order = sprite.order;
        at = parts.get(outer)?;
    }
}

/// Whether `scene` draws anything over `bounds` after `order`, or with it, other than `quad`.
fn covered(scene: &Scene, bounds: &Bounds<ScaledPixels>, order: u32, quad: &Quad) -> bool {
    let over = |other: u32, area: &Bounds<ScaledPixels>, mask: &ContentMask<ScaledPixels>| {
        other > order && area.intersect(&mask.bounds).intersects(bounds)
    };
    let same_order = |other: &Quad| {
        other.order == order
            && bytes_of(other) != bytes_of(quad)
            && other
                .bounds
                .intersect(&other.content_mask.bounds)
                .intersects(bounds)
    };
    scene
        .quads
        .iter()
        .any(|it| over(it.order, &it.bounds, &it.content_mask) || same_order(it))
        // A shadow reaches beyond its bounds, and a sprite may be turned: anywhere in the mask.
        || scene
            .shadows
            .iter()
            .any(|it| over(it.order, &it.content_mask.bounds, &it.content_mask))
        || scene
            .underlines
            .iter()
            .any(|it| over(it.order, &it.bounds, &it.content_mask))
        || scene.monochrome_sprites.iter().any(|it| {
            let area = if it.transformation == gpui::TransformationMatrix::unit() {
                &it.bounds
            } else {
                &it.content_mask.bounds
            };
            over(it.order, area, &it.content_mask)
        })
        || scene
            .polychrome_sprites
            .iter()
            .any(|it| over(it.order, &it.bounds, &it.content_mask))
        // Its order is not known here.
        || scene.paths.iter().any(|it| it.painted_bounds().intersects(bounds))
}

fn hash_primitives<T: Copy>(primitives: &[T], hasher: &mut DefaultHasher) {
    primitives.len().hash(hasher);
    for primitive in primitives {
        hasher.write(bytes_of(primitive));
    }
}

/// Only for the primitives of a scene.
fn bytes_of<T: Copy>(primitive: &T) -> &[u8] {
    // SAFETY: the primitives are `#[repr(C)]` plain data without padding, which each frame
    // copies to the GPU as bytes too.
    unsafe { std::slice::from_raw_parts(std::ptr::from_ref(primitive).cast(), size_of::<T>()) }
}

#[cfg(test)]
mod tests;
