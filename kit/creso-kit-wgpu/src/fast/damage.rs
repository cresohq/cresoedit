//! What a frame changed since the one the window shows, for the compositor.
//!
//! A frame is drawn whole, but the compositor is told which parts differ, so it does not blend
//! and scan out the entire window again because a cursor blinked. The parts come from comparing
//! the frame's primitives with those of the last presented one: primitives that are equal in
//! every byte, drawn in the same order, from textures nobody wrote to, make the same pixels.
//! Wherever that cannot be told cheaply, the whole window counts as changed.

use gpui::{
    Bounds, ContentMask, DynamicTextureId, LayerKey, MonochromeSprite, PaintedPath,
    PolychromeSprite, Quad, ScaledPixels, Scene, Shadow, SubpixelSprite, TileCoord,
    TransformationMatrix, Underline, decode_layer_tile,
};
use smallvec::SmallVec;

use crate::fast::frame::{FrameState, upload::bytes_of};
use crate::fast::layers::composite;
use crate::wgpu_renderer::{WgpuRenderer, WgpuRendererCore};

/// The most changed primitives compared one by one. A frame with more, such as one that
/// scrolled, changed most of the window.
const MAX_CHANGES: usize = 256;

/// How far to look for the place where the frames agree again after an inserted or removed
/// primitive.
const LOOKAHEAD: usize = 24;

/// The most regions a compositor is told; further ones are joined with the closest.
pub(crate) const MAX_REGIONS: usize = 8;

/// Regions are joined when that adds fewer device pixels than this.
const JOIN_AREA: u64 = 4096;

pub(crate) type Region = wgpu::Rect<u32>;

/// What a frame changed.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Damage {
    /// Everything, or it is not known.
    Full,
    /// Nothing outside these regions, in device pixels. None at all if the frame is the same.
    Regions(SmallVec<[Region; MAX_REGIONS]>),
}

impl Damage {
    pub(crate) fn is_nothing(&self) -> bool {
        matches!(self, Self::Regions(regions) if regions.is_empty())
    }

    /// The regions to present with, for which none means everything.
    pub(crate) fn regions(&self) -> &[Region] {
        match self {
            Self::Full => &[],
            Self::Regions(regions) => regions,
        }
    }
}

/// What became of a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Drawn {
    /// The surface shows it.
    Presented,
    /// The surface shows the same already, so nothing was drawn.
    Unchanged,
    /// It could not be drawn now.
    Failed,
}

/// Whether a frame may be compared with the one its surface shows.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Changes {
    Unknown,
    Compared,
}

impl FrameState {
    /// The surface gets other images, in another size or format: neither the tiles made for the
    /// old ones nor what was shown count any more.
    pub(crate) fn surface_changed(&mut self) {
        self.layers.clear();
        self.damage.reset();
    }
}

impl WgpuRenderer {
    pub fn draw(&mut self, scene: &Scene) -> bool {
        self.draw_whole(scene, Changes::Unknown) == Drawn::Presented
    }

    /// Like [`Self::draw`] for a surface that keeps showing what was presented to it until the
    /// next frame, whatever happens to its window: tells the compositor what the frame changes,
    /// and draws and presents nothing if that is nothing. State set on the surface for the frame
    /// then still has to be committed.
    pub fn draw_changes(&mut self, scene: &Scene) -> Drawn {
        self.draw_whole(scene, Changes::Compared)
    }
}

impl WgpuRendererCore {
    /// What `scene` changes in what a surface of `size` shows.
    pub(crate) fn changes(&mut self, scene: &Scene, size: (u32, u32)) -> Damage {
        self.atlas.before_frame();
        let state = &mut self.fast_frame;
        let layers = &mut state.layers;
        let damage = state
            .damage
            .changes(scene, size, self.atlas.freed(), |layer, tile| {
                layers.keeps(&scene.layers, layer, tile)
            });
        if damage.is_nothing() {
            // The layers' content goes on to the next generation without being drawn.
            let planned = layers.begin_frame(&scene.layers, composite::composited_tiles(scene));
            debug_assert!(
                planned.is_empty(),
                "an unchanged frame has tiles to rasterize"
            );
        }
        damage
    }

    /// Notes that the surface shows `scene` now, to compare the next frame with.
    pub(crate) fn note_presented(&mut self, scene: &Scene, size: (u32, u32), changes: Changes) {
        let damage = &mut self.fast_frame.damage;
        match changes {
            Changes::Compared => damage.presented(scene, size, self.atlas.freed()),
            Changes::Unknown => damage.reset(),
        }
    }
}

const fn region(x: u32, y: u32, w: u32, h: u32) -> Region {
    wgpu::Rect { x, y, w, h }
}

/// The primitives of the frame a window shows.
#[derive(Default)]
struct Shown {
    size: (u32, u32),
    /// The atlas's count of freed places when it was drawn.
    freed: u64,
    quads: Vec<Quad>,
    shadows: Vec<Shadow>,
    underlines: Vec<Underline>,
    monochrome_sprites: Vec<MonochromeSprite>,
    subpixel_sprites: Vec<SubpixelSprite>,
    polychrome_sprites: Vec<PolychromeSprite>,
    paths: Vec<PaintedPath>,
}

/// Compares each frame of a window with the one before.
#[derive(Default)]
pub(crate) struct DamageTracker {
    shown: Shown,
    valid: bool,
}

impl DamageTracker {
    /// The window shows something else than the last frame noted, or may: the next frame
    /// changes everything.
    pub(crate) fn reset(&mut self) {
        self.valid = false;
    }

    /// What `scene` changes in a window of `size`. `freed` is
    /// [`WgpuAtlas::freed`](crate::WgpuAtlas::freed), and `keeps` tells whether a scroll layer's tile looks as in the last frame.
    pub(crate) fn changes(
        &self,
        scene: &Scene,
        size: (u32, u32),
        freed: u64,
        keeps: impl Fn(LayerKey, TileCoord) -> bool,
    ) -> Damage {
        let shown = &self.shown;
        // Another glyph or image may be where a sprite that is still the same takes its pixels.
        if !self.valid || shown.size != size || shown.freed != freed {
            return Damage::Full;
        }
        let mut regions = Regions::new(size);
        let known =
            regions.compare(&shown.quads, &scene.quads, |quad| {
                clipped(quad.bounds, &quad.content_mask)
            }) && regions.compare(&shown.shadows, &scene.shadows, |shadow| {
                clipped(shadow.bounds, &shadow.content_mask)
            }) && regions.compare(&shown.underlines, &scene.underlines, |underline| {
                clipped(underline.bounds, &underline.content_mask)
            }) && regions.compare(
                &shown.monochrome_sprites,
                &scene.monochrome_sprites,
                |sprite| transformed(sprite.bounds, &sprite.content_mask, sprite.transformation),
            ) && regions.compare(&shown.subpixel_sprites, &scene.subpixel_sprites, |sprite| {
                transformed(sprite.bounds, &sprite.content_mask, sprite.transformation)
            }) && regions.compare(
                &shown.polychrome_sprites,
                &scene.polychrome_sprites,
                |sprite| clipped(sprite.bounds, &sprite.content_mask),
            ) && regions.compare_by(
                &shown.paths,
                &scene.paths,
                PaintedPath::draws_the_same,
                |path| clipped(path.painted_bounds(), path.content_mask()),
            );
        if !known {
            return Damage::Full;
        }
        // Sprites of what is drawn anew outside the atlas: a layer's tile that changed, and
        // textures whose content is not known here, a rounded clip's or the application's own.
        for sprite in &scene.polychrome_sprites {
            let texture = sprite.tile.texture_id;
            let same = match decode_layer_tile(texture, sprite.tile.tile_id) {
                Some((layer, tile)) => keeps(layer, tile),
                None => {
                    DynamicTextureId::from_atlas_texture_id(texture).is_none()
                        && crate::fast::rounded_clip::group(scene, texture).is_none()
                }
            };
            if !same {
                regions.add(clipped(sprite.bounds, &sprite.content_mask));
            }
        }
        regions.finish()
    }

    /// Notes that the window shows `scene` now.
    pub(crate) fn presented(&mut self, scene: &Scene, size: (u32, u32), freed: u64) {
        fn copy<T: Clone>(to: &mut Vec<T>, from: &[T]) {
            to.clear();
            to.extend_from_slice(from);
        }
        let shown = &mut self.shown;
        shown.size = size;
        shown.freed = freed;
        copy(&mut shown.quads, &scene.quads);
        copy(&mut shown.shadows, &scene.shadows);
        copy(&mut shown.underlines, &scene.underlines);
        copy(&mut shown.monochrome_sprites, &scene.monochrome_sprites);
        copy(&mut shown.subpixel_sprites, &scene.subpixel_sprites);
        copy(&mut shown.polychrome_sprites, &scene.polychrome_sprites);
        copy(&mut shown.paths, &scene.paths);
        self.valid = true;
    }
}

/// The part of `bounds` that `mask` lets through.
fn clipped(bounds: Bounds<ScaledPixels>, mask: &ContentMask<ScaledPixels>) -> Bounds<ScaledPixels> {
    bounds.intersect(&mask.bounds)
}

/// Where a sprite is drawn: anywhere in its mask if it is rotated or scaled.
fn transformed(
    bounds: Bounds<ScaledPixels>,
    mask: &ContentMask<ScaledPixels>,
    transformation: TransformationMatrix,
) -> Bounds<ScaledPixels> {
    if transformation == TransformationMatrix::unit() {
        clipped(bounds, mask)
    } else {
        mask.bounds
    }
}

/// The changed regions found so far.
struct Regions {
    size: (u32, u32),
    regions: SmallVec<[Region; MAX_REGIONS]>,
    /// Changed primitives that may still be found.
    left: usize,
}

impl Regions {
    fn new(size: (u32, u32)) -> Self {
        Self {
            size,
            regions: SmallVec::new(),
            left: MAX_CHANGES,
        }
    }

    /// [`Self::compare_by`] for primitives of plain data, by their bytes.
    fn compare<T: Copy>(
        &mut self,
        old: &[T],
        new: &[T],
        bounds: impl Fn(&T) -> Bounds<ScaledPixels>,
    ) -> bool {
        // SAFETY: the primitives are `#[repr(C)]` plain data without padding, which the frame
        // uploads to the GPU as bytes too.
        let bytes = |primitives: &[T]| -> *const [u8] { unsafe { bytes_of(primitives) } };
        // SAFETY: as above; the slices live as long as the calls.
        let same = |a: &[T], b: &[T]| unsafe { *bytes(a) == *bytes(b) };
        same(old, new)
            || self.compare_by(
                old,
                new,
                |a, b| same(std::slice::from_ref(a), std::slice::from_ref(b)),
                bounds,
            )
    }

    /// Adds where the primitives of one kind differ from the shown ones. Primitives that agree
    /// are paired up in order, so those between two pairs, and only those, draw something else.
    /// Returns false if there are too many.
    fn compare_by<T>(
        &mut self,
        old: &[T],
        new: &[T],
        same: impl Fn(&T, &T) -> bool,
        bounds: impl Fn(&T) -> Bounds<ScaledPixels>,
    ) -> bool {
        let (mut old, mut new) = (old, new);
        loop {
            let equal = old.iter().zip(new).take_while(|(a, b)| same(a, b)).count();
            (old, new) = (&old[equal..], &new[equal..]);
            // How many to skip on either side to agree again.
            let (removed, added) = match (old, new) {
                ([], []) => return true,
                ([], _) => (0, new.len()),
                (_, []) => (old.len(), 0),
                ([first_old, ..], [first_new, ..]) => (1..=LOOKAHEAD)
                    .find_map(|skip| {
                        if new.get(skip).is_some_and(|new| same(first_old, new)) {
                            Some((0, skip))
                        } else if old.get(skip).is_some_and(|old| same(old, first_new)) {
                            Some((skip, 0))
                        } else {
                            None
                        }
                    })
                    .unwrap_or((1, 1)),
            };
            let Some(left) = self.left.checked_sub(removed + added) else {
                return false;
            };
            self.left = left;
            let (gone, rest_old) = old.split_at(removed);
            let (come, rest_new) = new.split_at(added);
            for changed in gone.iter().chain(come) {
                self.add(bounds(changed));
            }
            (old, new) = (rest_old, rest_new);
        }
    }

    /// Adds a region, with the pixels its edges only touch.
    fn add(&mut self, bounds: Bounds<ScaledPixels>) {
        let (width, height) = self.size;
        let clamp = |at: f32, end: u32| at.clamp(0., end as f32) as u32;
        let left = clamp(bounds.left().0.floor() - 1., width);
        let top = clamp(bounds.top().0.floor() - 1., height);
        let right = clamp(bounds.right().0.ceil() + 1., width);
        let bottom = clamp(bounds.bottom().0.ceil() + 1., height);
        if bounds.is_empty() || right <= left || bottom <= top {
            return;
        }
        let mut added = region(left, top, right - left, bottom - top);
        // Joined with whatever it is close to, which may bring the result close to others.
        while let Some((index, growth)) = self
            .regions
            .iter()
            .map(|other| growth(other, &added))
            .enumerate()
            .min_by_key(|(_, growth)| *growth)
            && (growth < JOIN_AREA || self.regions.len() == MAX_REGIONS)
        {
            added = joined(&self.regions.swap_remove(index), &added);
        }
        self.regions.push(added);
    }

    fn finish(self) -> Damage {
        let (width, height) = self.size;
        let changed: u64 = self.regions.iter().map(area).sum();
        if changed * 2 > u64::from(width) * u64::from(height) {
            Damage::Full
        } else {
            Damage::Regions(self.regions)
        }
    }
}

fn area(region: &Region) -> u64 {
    u64::from(region.w) * u64::from(region.h)
}

fn joined(a: &Region, b: &Region) -> Region {
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    let right = (a.x + a.w).max(b.x + b.w);
    let bottom = (a.y + a.h).max(b.y + b.h);
    region(x, y, right - x, bottom - y)
}

/// The device pixels that joining two regions adds to them.
fn growth(a: &Region, b: &Region) -> u64 {
    area(&joined(a, b)).saturating_sub(area(a) + area(b))
}
