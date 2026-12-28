// Modified by Longbridge for gpui-fast.
//! Window composition: native views between GPUI's content and its overlays.
//!
//! Ported from zed-industries/zed#62379. A window paints one scene, as
//! always, but can present it on several ordered surfaces, so that a
//! platform-native view (a `WKWebView`, a WebView2, a Wayland subsurface fed
//! by another GPU producer) sits above GPUI's base content and below its
//! overlays — popovers, dialogs, menus, tooltips:
//!
//! ```text
//! front  GPUI overlay   deferred and window-level draws
//!        native surface  WKWebView / WebView2 / wl_subsurface / X11 child
//! back   GPUI base       the root view
//! ```
//!
//! [`CompositionTree`] holds each surface's identity, parent and sibling
//! order. The frame records, as it paints, which GPUI surface each stretch
//! of the scene targets ([`SurfaceStarts`]); presenting splits the scene
//! along those stretches into a [`ComposedScene`], and the platform draws
//! each surface's part onto its own layer, visual or subsurface.
//!
//! Composition is opt-in: until [`Window::enable_window_composition`] is
//! called, a window presents its scene with `PlatformWindow::draw`, as
//! upstream does. A window that composes but holds no surface beyond its
//! base and overlay surfaces presents the same way, and gives the platform
//! only its base surface, so the overlay's layer, view and textures are
//! released until another surface is added.
//!
//! Unlike the upstream pull request, a view drawn again from last frame
//! (every retained view, here) carries the surface switches it made with it:
//! [`reuse_starts`] copies them along with its scene.
//!
//! Also unlike it, a native surface stacks with the element hosting it. One
//! positioned while a deferred draw is prepainted, a web page in a dialog or
//! sheet, is hosted on the overlay surface, so it moves above that surface
//! instead of under the dialog's own background; positioned while the root
//! view is prepainted, it moves back below it. Overlays drawn over a native
//! surface hosted on the overlay surface are then covered by it.

use crate::window::PaintIndex;
use crate::{
    Bounds, DevicePixels, DispatchEventResult, Hitbox, HitboxBehavior, HitboxId, MouseButton,
    MouseExitEvent, MouseMoveEvent, Pixels, PlatformInput, PlatformWindow, Point, Scene, Window,
    scene::PaintOperation,
};
use anyhow::{Context as _, Result, anyhow, bail};
use gpui_util::ResultExt as _;
use gpui_util::collections::FxHashMap;
use slotmap::SlotMap;
use std::{
    any::Any,
    cell::{Cell, RefCell},
    ops::Range,
    rc::Rc,
};

slotmap::new_key_type! {
    /// Stable identity for a surface in a window composition tree.
    pub struct CompositionSurfaceId;
}

/// The renderer or platform facility responsible for a composition surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompositionSurfaceKind {
    /// A surface rendered from a range of GPUI scene operations.
    Gpui,
    /// A surface whose content is supplied by a platform-native view or visual.
    Native,
    /// A surface whose content is supplied by an external GPU producer.
    ExternalGpu,
}

#[derive(Clone)]
struct CompositionSurfaceNode {
    kind: CompositionSurfaceKind,
    parent: Option<CompositionSurfaceId>,
    children: Vec<CompositionSurfaceId>,
}

/// The surfaces of a window, as a forest ordered bottom to top.
#[derive(Clone)]
pub(crate) struct CompositionTree {
    surfaces: SlotMap<CompositionSurfaceId, CompositionSurfaceNode>,
    roots: Vec<CompositionSurfaceId>,
}

impl CompositionTree {
    pub(crate) fn new() -> Self {
        Self {
            surfaces: SlotMap::with_key(),
            roots: Vec::new(),
        }
    }

    /// Adds a surface above its future siblings.
    pub(crate) fn insert(
        &mut self,
        kind: CompositionSurfaceKind,
        parent: Option<CompositionSurfaceId>,
    ) -> Result<CompositionSurfaceId> {
        if let Some(parent) = parent {
            self.surface(parent)?;
        }

        let surface = self.surfaces.insert(CompositionSurfaceNode {
            kind,
            parent,
            children: Vec::new(),
        });
        self.siblings_mut(parent)?.push(surface);
        Ok(surface)
    }

    /// Removes a surface, putting its children where it was.
    pub(crate) fn remove(&mut self, surface: CompositionSurfaceId) -> Result<()> {
        let parent = self.surface(surface)?.parent;
        let children = self.surface(surface)?.children.clone();
        let siblings = self.siblings_mut(parent)?;
        let index = siblings
            .iter()
            .position(|candidate| *candidate == surface)
            .ok_or_else(|| anyhow!("composition surface is missing from its parent"))?;
        siblings.splice(index..=index, children.iter().copied());
        for child in children {
            self.surface_mut(child)?.parent = parent;
        }
        self.surfaces.remove(surface);
        Ok(())
    }

    pub(crate) fn place_above(
        &mut self,
        surface: CompositionSurfaceId,
        sibling: CompositionSurfaceId,
    ) -> Result<()> {
        self.place_relative(surface, sibling, true)
    }

    pub(crate) fn place_below(
        &mut self,
        surface: CompositionSurfaceId,
        sibling: CompositionSurfaceId,
    ) -> Result<()> {
        self.place_relative(surface, sibling, false)
    }

    pub(crate) fn kind(&self, surface: CompositionSurfaceId) -> Result<CompositionSurfaceKind> {
        Ok(self.surface(surface)?.kind)
    }

    pub(crate) fn parent(
        &self,
        surface: CompositionSurfaceId,
    ) -> Result<Option<CompositionSurfaceId>> {
        Ok(self.surface(surface)?.parent)
    }

    /// How many surfaces the tree holds.
    pub(crate) fn len(&self) -> usize {
        self.surfaces.len()
    }

    /// Every surface, parents before their children, bottom to top.
    pub(crate) fn flattened(&self) -> Vec<CompositionSurfaceId> {
        let mut surfaces = Vec::with_capacity(self.surfaces.len());
        for root in &self.roots {
            self.flatten_into(*root, &mut surfaces);
        }
        surfaces
    }

    fn place_relative(
        &mut self,
        surface: CompositionSurfaceId,
        sibling: CompositionSurfaceId,
        above: bool,
    ) -> Result<()> {
        if surface == sibling {
            bail!("a composition surface cannot be ordered relative to itself");
        }
        let parent = self.surface(surface)?.parent;
        if self.surface(sibling)?.parent != parent {
            bail!("composition surfaces must share a parent to be reordered");
        }

        let siblings = self.siblings_mut(parent)?;
        siblings.retain(|candidate| *candidate != surface);
        let sibling_index = siblings
            .iter()
            .position(|candidate| *candidate == sibling)
            .ok_or_else(|| anyhow!("composition sibling is missing from its parent"))?;
        let index = sibling_index + usize::from(above);
        siblings.insert(index, surface);
        Ok(())
    }

    fn surface(&self, surface: CompositionSurfaceId) -> Result<&CompositionSurfaceNode> {
        self.surfaces
            .get(surface)
            .ok_or_else(|| anyhow!("composition surface does not exist"))
    }

    fn surface_mut(
        &mut self,
        surface: CompositionSurfaceId,
    ) -> Result<&mut CompositionSurfaceNode> {
        self.surfaces
            .get_mut(surface)
            .ok_or_else(|| anyhow!("composition surface does not exist"))
    }

    fn siblings_mut(
        &mut self,
        parent: Option<CompositionSurfaceId>,
    ) -> Result<&mut Vec<CompositionSurfaceId>> {
        match parent {
            Some(parent) => Ok(&mut self.surface_mut(parent)?.children),
            None => Ok(&mut self.roots),
        }
    }

    fn flatten_into(
        &self,
        surface: CompositionSurfaceId,
        flattened: &mut Vec<CompositionSurfaceId>,
    ) {
        flattened.push(surface);
        if let Some(surface) = self.surfaces.get(surface) {
            for child in &surface.children {
                self.flatten_into(*child, flattened);
            }
        }
    }
}

/// Splits a scene of `scene_len` operations along `starts`, the points where
/// painting switched GPUI surface, into one layer per GPUI surface of `tree`,
/// in composition order.
pub(crate) fn composed_scene_layers(
    tree: &CompositionTree,
    starts: &[(CompositionSurfaceId, usize)],
    scene_len: usize,
) -> Result<Vec<ComposedSceneLayer>> {
    let mut ranges_by_surface = FxHashMap::<_, Vec<Range<usize>>>::default();
    for (index, (surface, start)) in starts.iter().enumerate() {
        if tree.kind(*surface)? != CompositionSurfaceKind::Gpui {
            bail!("scene operations target a non-GPUI composition surface");
        }
        let end = starts
            .get(index + 1)
            .map_or(scene_len, |(_, next_start)| *next_start);
        if *start > end || end > scene_len {
            bail!("composition scene ranges are not monotonic");
        }
        if *start < end {
            ranges_by_surface
                .entry(*surface)
                .or_default()
                .push(*start..end);
        }
    }

    let mut layers = Vec::new();
    for surface in tree.flattened() {
        if tree.kind(surface)? == CompositionSurfaceKind::Gpui {
            layers.push(ComposedSceneLayer {
                surface,
                ranges: ranges_by_surface.remove(&surface).unwrap_or_default(),
            });
        }
    }
    Ok(layers)
}

/// A platform attachment participating in a window composition tree.
pub trait PlatformSurfaceAttachment {
    /// Updates the native surface geometry in window-content device pixels.
    fn set_bounds(&self, bounds: Bounds<DevicePixels>) -> Result<()>;
    /// Returns the native surface geometry in window-content device pixels.
    fn bounds(&self) -> Bounds<DevicePixels>;
    /// Updates the window-content origin of the surface's composition parent.
    /// Platform adapters use this to preserve window-coordinate geometry when
    /// a surface is nested.
    fn set_parent_origin(&self, origin: Point<DevicePixels>) -> Result<()>;
    /// Rebinds externally owned content after the platform compositor has been
    /// recreated. Native surfaces managed by GPUI may use the default no-op.
    fn compositor_recreated(&self, _platform_context: &dyn Any) -> Result<()> {
        Ok(())
    }
    /// Registers a callback that reattaches native content when the platform
    /// attachment object changes after compositor recovery.
    fn set_compositor_recreated_callback(
        &self,
        _callback: Rc<dyn Fn(Box<dyn Any>) -> Result<()>>,
    ) -> Result<()> {
        bail!("compositor recreation callbacks are not supported")
    }
    /// Updates whether the native surface participates in composition.
    fn set_visible(&self, visible: bool) -> Result<()>;
    /// Whether GPUI forwards pointer input to a windowless consumer.
    /// OS-managed child views keep their native event path by default.
    fn input_forwarding(&self) -> bool {
        false
    }
    /// Returns the platform attachment object: an `NSView` pointer as `usize`
    /// on macOS, an `IDCompositionVisual` as `windows::core::IUnknown` on
    /// Windows, a `raw_window_handle::RawWindowHandle` on Linux.
    fn platform_handle(&self) -> Result<Box<dyn Any>>;
}

/// The ranges of a GPUI scene rendered onto one composition surface.
#[derive(Clone, Debug)]
pub struct ComposedSceneLayer {
    /// The GPUI composition surface receiving these scene ranges.
    pub surface: CompositionSurfaceId,
    /// Paint-operation ranges belonging to the surface.
    pub ranges: Vec<Range<usize>>,
}

/// A scene split across GPUI surfaces in composition order.
pub struct ComposedScene<'a> {
    scene: &'a Scene,
    layers: Vec<ComposedSceneLayer>,
    input: &'a SurfaceInput,
}

impl<'a> ComposedScene<'a> {
    pub(crate) fn new(
        scene: &'a Scene,
        layers: Vec<ComposedSceneLayer>,
        input: &'a SurfaceInput,
    ) -> Self {
        Self {
            scene,
            layers,
            input,
        }
    }

    /// The prepared, clipped input regions belonging to this GPUI surface.
    /// Regions retain their stacking order and mouse/scroll behavior.
    pub fn layer_hitboxes(&self, layer: &ComposedSceneLayer) -> &[Hitbox] {
        self.input
            .hitboxes
            .get(&layer.surface)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    /// Returns the complete scene containing all GPUI planes.
    pub fn scene(&self) -> &'a Scene {
        self.scene
    }

    /// Returns the GPUI surface layers in composition order.
    pub fn layers(&self) -> &[ComposedSceneLayer] {
        &self.layers
    }

    /// Returns the part of the scene `layer` covers as a finished scene of
    /// its own, ready to draw onto the layer's surface.
    pub fn layer_scene(&self, layer: &ComposedSceneLayer) -> Result<Scene> {
        let mut scene = Scene::default();
        for range in &layer.ranges {
            scene.replay_balanced(range.clone(), self.scene)?;
        }
        scene.finish();
        Ok(scene)
    }
}

/// A platform surface participating in window composition.
#[derive(Clone)]
pub struct PlatformCompositionSurface {
    /// Stable identity in the window composition tree.
    pub id: CompositionSurfaceId,
    /// Parent surface, or `None` for a root surface.
    pub parent: Option<CompositionSurfaceId>,
    /// This surface's origin in window-content device pixels. GPUI surfaces
    /// use the window origin because their backing scenes remain window-based.
    pub window_origin: Point<DevicePixels>,
    /// The parent surface's origin in window-content device pixels.
    pub parent_origin: Point<DevicePixels>,
    /// Native or external surface bounds in window-content device pixels.
    /// GPUI surfaces use the full window and therefore have no explicit bounds.
    pub window_bounds: Option<Bounds<DevicePixels>>,
    /// Renderer or attachment supplying this surface's content.
    pub content: PlatformCompositionSurfaceContent,
}

/// Content attached to a platform composition surface.
#[derive(Clone)]
pub enum PlatformCompositionSurfaceContent {
    /// A surface rendered by GPUI.
    Gpui,
    /// A surface backed by a platform-native view or visual.
    Native(Rc<dyn PlatformSurfaceAttachment>),
    /// A surface backed by an external GPU producer.
    ExternalGpu(Rc<dyn PlatformSurfaceAttachment>),
}

/// What `PlatformWindow::draw_composed` does on a platform without
/// composition: draws the whole scene on the window's one surface.
pub(crate) fn draw_uncomposed<W: PlatformWindow + ?Sized>(window: &W, scene: ComposedScene<'_>) {
    window.draw(scene.scene());
}

/// What the `PlatformWindow` composition methods return on a platform
/// without composition.
pub(crate) fn unsupported<T>(what: &str) -> Result<T> {
    bail!("{what} is not supported on this platform")
}

impl crate::Background {
    /// Returns whether the background covers its bounds with no translucency,
    /// so a platform compositing native content below it can cut that
    /// content out instead of blending it.
    pub fn is_opaque(&self) -> bool {
        match self.tag {
            crate::color::BackgroundTag::Solid => self.solid.is_opaque(),
            crate::color::BackgroundTag::LinearGradient => {
                self.colors.iter().all(|stop| stop.color.is_opaque())
            }
            crate::color::BackgroundTag::PatternSlash
            | crate::color::BackgroundTag::Checkerboard => false,
        }
    }
}

impl Scene {
    /// Returns whether the scene contains no drawable primitives.
    ///
    /// A scene may have paint operations that only open and close empty layers,
    /// so `len() == 0` is not equivalent to having no visible primitives.
    /// Transparent input regions are prepared separately from this scene.
    pub fn is_empty(&self) -> bool {
        self.shadows.is_empty()
            && self.quads.is_empty()
            && self.paths.is_empty()
            && self.underlines.is_empty()
            && self.monochrome_sprites.is_empty()
            && self.subpixel_sprites.is_empty()
            && self.polychrome_sprites.is_empty()
            && self.surfaces.is_empty()
            && self.native_views.is_empty()
    }

    /// Replays a range as a self-contained scene, restoring any layers that
    /// were active at the start of the range and closing those still active at
    /// its end. The scroll layers whose tiles the range composites come along.
    pub fn replay_balanced(&mut self, range: Range<usize>, previous_scene: &Scene) -> Result<()> {
        anyhow::ensure!(
            range.start <= range.end,
            "scene replay range starts after its end"
        );
        let prefix = previous_scene
            .paint_operations
            .get(..range.start)
            .context("scene replay range starts past the scene")?;
        let operations = previous_scene
            .paint_operations
            .get(range.clone())
            .context("scene replay range ends past the scene")?;
        let mut active_layers = Vec::new();
        let mut active_clips = Vec::new();
        for operation in prefix {
            match operation {
                PaintOperation::StartLayer(bounds) => active_layers.push(*bounds),
                PaintOperation::EndLayer => {
                    anyhow::ensure!(
                        active_layers.pop().is_some(),
                        "source scene closes a layer that is not open"
                    );
                }
                PaintOperation::Primitive(_) => {}
                PaintOperation::FastRoundedClip(clip) => {
                    crate::fast::rounded_clip::track(*clip, &mut active_clips)?
                }
            }
        }

        crate::fast::layers::paint::replay_layers(self, range, previous_scene);
        for bounds in &active_layers {
            self.push_layer(*bounds);
        }
        for shape in &active_clips {
            crate::fast::rounded_clip::record(
                self,
                crate::fast::rounded_clip::ClipOperation::Begin(*shape),
            );
        }
        for operation in operations {
            match operation {
                PaintOperation::Primitive(primitive) => self.insert_primitive(primitive.clone()),
                PaintOperation::StartLayer(bounds) => {
                    active_layers.push(*bounds);
                    self.push_layer(*bounds);
                }
                PaintOperation::EndLayer => {
                    anyhow::ensure!(
                        active_layers.pop().is_some(),
                        "scene replay range closes a layer that is not open"
                    );
                    self.pop_layer();
                }
                PaintOperation::FastRoundedClip(clip) => {
                    crate::fast::rounded_clip::track(*clip, &mut active_clips)?;
                    crate::fast::rounded_clip::record(self, *clip);
                }
            }
        }
        for _ in active_layers {
            self.pop_layer();
        }
        for _ in active_clips {
            crate::fast::rounded_clip::record(self, crate::fast::rounded_clip::ClipOperation::End);
        }
        Ok(())
    }
}

/// Where each stretch of a frame's scene is presented: the GPUI surface
/// painting switched to, and the scene length at the switch.
#[derive(Default)]
pub(crate) struct SurfaceStarts(Vec<(CompositionSurfaceId, usize)>);

/// Composition ownership accompanies existing hitbox identities through retained
/// and scroll-layer replay; no second layout or input tree is built.
#[derive(Default)]
pub(crate) struct SurfaceInput {
    order: Vec<(CompositionSurfaceId, Option<Bounds<Pixels>>)>,
    scope: Option<CompositionSurfaceId>,
    base: Option<CompositionSurfaceId>,
    owners: FxHashMap<HitboxId, CompositionSurfaceId>,
    hitboxes: FxHashMap<CompositionSurfaceId, Vec<Hitbox>>,
}

impl SurfaceInput {
    pub(crate) fn clear(&mut self) {
        self.scope = None;
        self.base = None;
        self.order.clear();
        self.owners.clear();
        for hitboxes in self.hitboxes.values_mut() {
            hitboxes.clear();
        }
    }
}

fn begin_input(window: &mut Window, overlay: bool) {
    let state = window.fast_composition.0.borrow();
    state
        .prepainting
        .set(Some(if overlay { Host::Overlay } else { Host::Base }));
    let input = &mut window.next_frame.fast_composition_input;
    input.base = (!state.platform_surfaces.is_empty()).then_some(state.base_surface);
    input.scope = state.enabled.then_some(if overlay {
        state.overlay_surface
    } else {
        state.base_surface
    });
}

pub(crate) fn input_surface(window: &Window) -> Option<CompositionSurfaceId> {
    window.next_frame.fast_composition_input.scope
}

/// How many times an element placed a native or external GPU surface while
/// `window` prepainted, as a web view does from its prepaint: content that
/// placed one between two counts must be prepainted for it to stay in place.
/// An element hosting a surface sets its bounds each time it is prepainted,
/// as it inserts its hitbox, and not from paint, where its surface would not
/// be stacked with its host either.
pub(crate) fn surfaces_placed(window: &Window) -> u64 {
    window.fast_composition.0.borrow().placements.get()
}

/// Native views move with their GPUI elements each frame, like composition
/// surfaces. A scrolling container must keep prepainting their placements.
pub(crate) fn note_native_view_placement(window: &Window) {
    let state = window.fast_composition.0.borrow();
    state.placements.set(state.placements.get() + 1);
}

pub(crate) fn record_input(window: &mut Window, id: HitboxId) {
    let input = &mut window.next_frame.fast_composition_input;
    if let (Some(base), Some(surface)) = (input.base, input.scope) {
        if surface != base {
            input.owners.insert(id, surface);
        }
    }
}

pub(crate) fn finish_input(window: &mut Window) {
    synchronize_geometry(window);
    let scale = window.scale_factor();
    let state = window.fast_composition.0.borrow();
    let input = &mut window.next_frame.fast_composition_input;
    if !state.enabled || state.platform_surfaces.is_empty() {
        input.hitboxes.clear();
        return;
    }
    input
        .hitboxes
        .retain(|surface, _| state.tree.kind(*surface).is_ok());
    for surface in state.input_order.iter().copied() {
        let native = state.platform_surfaces.get(&surface).map(|native| {
            input_bounds(&state, surface, native.bounds().to_pixels(scale), scale)
                .unwrap_or_default()
        });
        input.order.push((surface, native));
    }
    for hitbox in &window.next_frame.hitboxes {
        let surface = input
            .owners
            .get(&hitbox.id)
            .or_else(|| {
                window
                    .rendered_frame
                    .fast_composition_input
                    .owners
                    .get(&hitbox.id)
            })
            .copied()
            .unwrap_or(state.base_surface);
        if !matches!(state.tree.kind(surface), Ok(CompositionSurfaceKind::Gpui)) {
            continue;
        }
        if surface != state.base_surface {
            input.owners.insert(hitbox.id, surface);
        }
        let bounds = hitbox.bounds.intersect(&hitbox.content_mask.bounds);
        let Some(bounds) = input_bounds(&state, surface, bounds, scale) else {
            continue;
        };
        if !bounds.is_empty() {
            let mut clipped = hitbox.clone();
            clipped.bounds = bounds;
            input.hitboxes.entry(surface).or_default().push(clipped);
        }
    }
}

/// Native content blocks GPUI hover and click targets behind it, while keeping
/// the existing GPUI scroll blockers and capture dispatch unchanged.
pub(crate) fn hit_test(
    frame: &crate::window::Frame,
    point: Point<Pixels>,
) -> Option<crate::window::HitTest> {
    let input = &frame.fast_composition_input;
    if input.order.is_empty() {
        return None;
    }
    let mut result = crate::window::HitTest::default();
    let mut hover = None;
    'surfaces: for (surface, native) in input.order.iter().rev() {
        if let Some(bounds) = native {
            if bounds.contains(&point) {
                break;
            }
            continue;
        }
        let Some(hitboxes) = input.hitboxes.get(surface) else {
            continue;
        };
        for hitbox in hitboxes.iter().rev() {
            if hitbox.bounds.contains(&point) {
                result.ids.push(hitbox.id);
                if hover.is_none() && hitbox.behavior == HitboxBehavior::BlockMouseExceptScroll {
                    hover = Some(result.ids.len());
                }
                if hitbox.behavior == HitboxBehavior::BlockMouse {
                    break 'surfaces;
                }
            }
        }
    }
    result.hover_hitbox_count = hover.unwrap_or(result.ids.len());
    Some(result)
}

impl SurfaceStarts {
    pub(crate) fn clear(&mut self) {
        self.0.clear();
    }

    fn current(&self) -> Option<CompositionSurfaceId> {
        self.0.last().map(|(surface, _)| *surface)
    }

    fn switch_to(&mut self, surface: CompositionSurfaceId, scene_len: usize) {
        if self.current() == Some(surface) {
            return;
        }
        self.0.push((surface, scene_len));
    }
}

/// The GPUI surface an element hosting a native surface is drawn on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Host {
    /// The root view, drawn on the base surface.
    Base,
    /// A deferred or window-level draw, drawn on the overlay surface.
    Overlay,
}

/// A window's composition: its surface tree, the platform surfaces in it and
/// whether the window presents through it.
pub(crate) struct WindowCompositionState {
    tree: CompositionTree,
    platform_surfaces: FxHashMap<CompositionSurfaceId, Rc<ManagedPlatformSurface>>,
    base_surface: CompositionSurfaceId,
    overlay_surface: CompositionSurfaceId,
    geometry_dirty: Rc<Cell<bool>>,
    /// What the window is prepainting, while it prepaints a frame.
    prepainting: Rc<Cell<Option<Host>>>,
    /// How many times a platform surface was placed while the window
    /// prepainted. See [`surfaces_placed`].
    placements: Rc<Cell<u64>>,
    /// Whether [`Window::enable_window_composition`] was called; the window
    /// presents through its composition only while it also
    /// [`splits`](Self::splits).
    enabled: bool,
    input_order: Vec<CompositionSurfaceId>,
    visible: FxHashMap<CompositionSurfaceId, Rc<Cell<bool>>>,
    input_handlers: FxHashMap<CompositionSurfaceId, Rc<RefCell<NativeInputHandler>>>,
    pointer_capture: Option<CompositionSurfaceId>,
    pressed_buttons: Vec<MouseButton>,
    hovered_native: Option<CompositionSurfaceId>,
}

/// The surfaces every composition tree holds: the base and the overlay.
const DEFAULT_SURFACES: usize = 2;

impl WindowCompositionState {
    /// Whether the tree holds a surface beyond the base and overlay surfaces,
    /// so the scene must be split for something to draw between or around
    /// them. Without one, the whole scene on the base surface draws the same.
    fn splits(&self) -> bool {
        self.tree.len() > DEFAULT_SURFACES
    }
}

type NativeInputHandler = Box<dyn FnMut(&PlatformInput) -> DispatchEventResult>;

/// The [`Window`] field holding its composition.
pub(crate) struct WindowCompositionHandle(Rc<RefCell<WindowCompositionState>>);

impl Default for WindowCompositionHandle {
    fn default() -> Self {
        let mut tree = CompositionTree::new();
        let base_surface = tree
            .insert(CompositionSurfaceKind::Gpui, None)
            .expect("a root can always be inserted");
        let overlay_surface = tree
            .insert(CompositionSurfaceKind::Gpui, None)
            .expect("a root can always be inserted");
        Self(Rc::new(RefCell::new(WindowCompositionState {
            tree,
            platform_surfaces: FxHashMap::default(),
            base_surface,
            overlay_surface,
            geometry_dirty: Rc::new(Cell::new(false)),
            prepainting: Rc::new(Cell::new(None)),
            placements: Rc::new(Cell::new(0)),
            enabled: false,
            input_order: Vec::new(),
            visible: FxHashMap::default(),
            input_handlers: FxHashMap::default(),
            pointer_capture: None,
            pressed_buttons: Vec::new(),
            hovered_native: None,
        })))
    }
}

/// A platform surface whose bounds changes mark the window's composition
/// geometry for synchronization at the next present.
struct ManagedPlatformSurface {
    platform_surface: Rc<dyn PlatformSurfaceAttachment>,
    bounds: Cell<Bounds<DevicePixels>>,
    geometry_dirty: Rc<Cell<bool>>,
    visible: Rc<Cell<bool>>,
    input_forwarding: Cell<bool>,
    prepainting: Rc<Cell<Option<Host>>>,
    placements: Rc<Cell<u64>>,
    /// The surface its host was last prepainted on.
    host: Cell<Host>,
    /// Whether `host` changed since the surface was last restacked.
    restack: Cell<bool>,
}

impl ManagedPlatformSurface {}

impl PlatformSurfaceAttachment for ManagedPlatformSurface {
    fn set_bounds(&self, bounds: Bounds<DevicePixels>) -> Result<()> {
        if let Some(host) = self.prepainting.get() {
            // Counted before the early return below: an element placing its
            // surface where it already is was placed all the same.
            self.placements.set(self.placements.get() + 1);
            if self.host.replace(host) != host {
                self.restack.set(true);
                self.geometry_dirty.set(true);
            }
        }
        if self.bounds.get() == bounds {
            return Ok(());
        }
        self.platform_surface.set_bounds(bounds)?;
        self.bounds.set(bounds);
        self.geometry_dirty.set(true);
        Ok(())
    }

    fn bounds(&self) -> Bounds<DevicePixels> {
        self.bounds.get()
    }

    fn set_parent_origin(&self, origin: Point<DevicePixels>) -> Result<()> {
        self.platform_surface.set_parent_origin(origin)
    }

    fn compositor_recreated(&self, platform_context: &dyn Any) -> Result<()> {
        self.platform_surface.compositor_recreated(platform_context)
    }

    fn set_compositor_recreated_callback(
        &self,
        callback: Rc<dyn Fn(Box<dyn Any>) -> Result<()>>,
    ) -> Result<()> {
        self.platform_surface
            .set_compositor_recreated_callback(callback)
    }

    fn set_visible(&self, visible: bool) -> Result<()> {
        if self.visible.get() == visible {
            return Ok(());
        }
        self.platform_surface.set_visible(visible)?;
        self.visible.set(visible);
        self.geometry_dirty.set(true);
        Ok(())
    }

    fn input_forwarding(&self) -> bool {
        self.input_forwarding.get() && self.visible.get()
    }

    fn platform_handle(&self) -> Result<Box<dyn Any>> {
        self.platform_surface.platform_handle()
    }
}

struct WindowCompositionSurfaceInner {
    id: CompositionSurfaceId,
    platform_surface: Option<Rc<dyn PlatformSurfaceAttachment>>,
}

/// A stable handle to a surface in a window composition tree.
#[derive(Clone)]
pub struct WindowCompositionSurface(Rc<WindowCompositionSurfaceInner>);

impl WindowCompositionSurface {}

/// Controls the surface tree composited into a window.
pub struct WindowComposition<'a> {
    platform_window: &'a dyn PlatformWindow,
    state: Rc<RefCell<WindowCompositionState>>,
}

impl WindowComposition<'_> {
    /// Creates another GPUI-rendered surface in the composition tree. Paint
    /// onto it with [`Window::with_composition_surface`].
    pub fn create_gpui_surface(
        &self,
        parent: Option<CompositionSurfaceId>,
    ) -> Result<WindowCompositionSurface> {
        let id = self
            .state
            .borrow_mut()
            .tree
            .insert(CompositionSurfaceKind::Gpui, parent)?;
        if let Err(error) = self.synchronize_platform_order() {
            self.state.borrow_mut().tree.remove(id)?;
            self.synchronize_platform_order().log_err();
            return Err(error);
        }
        Ok(surface_handle(id, None))
    }

    /// Hands the platform the tree's order and every surface's geometry.
    fn synchronize_platform_order(&self) -> Result<()> {
        let surfaces = self.platform_order()?;
        self.platform_window.set_composition_order(&surfaces)?;
        let state = self.state.borrow();
        state.geometry_dirty.set(false);
        drop(state);
        self.state.borrow_mut().input_order = surfaces.iter().map(|surface| surface.id).collect();
        Ok(())
    }

    /// The tree's surfaces in order, with their geometry, as the platform is
    /// handed them. The overlay surface is left out while the scene is not
    /// split, so the platform releases what draws it.
    fn platform_order(&self) -> Result<Vec<PlatformCompositionSurface>> {
        let state = self.state.borrow();
        let mut origins = FxHashMap::default();
        let mut surfaces = Vec::new();
        let splits = state.splits();
        for id in state.tree.flattened() {
            if !splits && id == state.overlay_surface {
                continue;
            }
            let parent = state.tree.parent(id)?;
            let parent_origin = parent
                .and_then(|parent| origins.get(&parent).copied())
                .unwrap_or_default();
            let content = match state.tree.kind(id)? {
                CompositionSurfaceKind::Gpui => PlatformCompositionSurfaceContent::Gpui,
                CompositionSurfaceKind::Native => PlatformCompositionSurfaceContent::Native(
                    state
                        .platform_surfaces
                        .get(&id)
                        .context("native composition surface is missing")?
                        .clone(),
                ),
                CompositionSurfaceKind::ExternalGpu => {
                    PlatformCompositionSurfaceContent::ExternalGpu(
                        state
                            .platform_surfaces
                            .get(&id)
                            .context("external GPU composition surface is missing")?
                            .clone(),
                    )
                }
            };
            let window_bounds = match &content {
                PlatformCompositionSurfaceContent::Gpui => None,
                PlatformCompositionSurfaceContent::Native(platform_surface)
                | PlatformCompositionSurfaceContent::ExternalGpu(platform_surface) => {
                    Some(platform_surface.bounds())
                }
            };
            let window_origin = window_bounds.map_or_else(Point::default, |bounds| bounds.origin);
            origins.insert(id, window_origin);
            surfaces.push(PlatformCompositionSurface {
                id,
                parent,
                window_origin,
                parent_origin,
                window_bounds,
                content,
            });
        }
        Ok(surfaces)
    }
}

fn surface_handle(
    id: CompositionSurfaceId,
    platform_surface: Option<Rc<dyn PlatformSurfaceAttachment>>,
) -> WindowCompositionSurface {
    WindowCompositionSurface(Rc::new(WindowCompositionSurfaceInner {
        id,
        platform_surface,
    }))
}

impl Window {
    /// Enables native window composition and returns its controller.
    ///
    /// GPUI's root scene is rendered below surfaces created by the controller,
    /// while deferred and window-level overlays are rendered above them.
    pub fn enable_window_composition(&self) -> Result<WindowComposition<'_>> {
        self.platform_window.enable_window_composition()?;
        let composition = WindowComposition {
            platform_window: self.platform_window.as_ref(),
            state: self.fast_composition.0.clone(),
        };
        composition.synchronize_platform_order()?;
        composition.state.borrow_mut().enabled = true;
        Ok(composition)
    }

    /// Prepaints or paints an element scope on a GPUI composition surface,
    /// then restores the previous surface. Wrap both phases when selecting a
    /// surface explicitly so its input regions follow its painted content.
    ///
    /// Inside a scroll layer, whose content is composited from tiles, the
    /// scope paints where the layer does.
    pub fn with_composition_surface<R>(
        &mut self,
        surface: CompositionSurfaceId,
        paint: impl FnOnce(&mut Self) -> R,
    ) -> Result<R> {
        self.invalidator.debug_assert_paint_or_prepaint();
        anyhow::ensure!(
            self.fast_composition.0.borrow().tree.kind(surface)? == CompositionSurfaceKind::Gpui,
            "paint operations can only target GPUI composition surfaces"
        );
        if self.fast_layers.painting.is_some() {
            return Ok(paint(self));
        }
        if self.invalidator.inner.borrow().draw_phase == crate::window::DrawPhase::Prepaint {
            let previous = self
                .next_frame
                .fast_composition_input
                .scope
                .replace(surface);
            let result = paint(self);
            self.next_frame.fast_composition_input.scope = previous;
            return Ok(result);
        }
        let previous_surface = self
            .next_frame
            .fast_composition_starts
            .current()
            .context("composition paint scope has no base surface")?;
        switch_surface(self, surface);
        let result = paint(self);
        switch_surface(self, previous_surface);
        Ok(result)
    }
}

fn switch_surface(window: &mut Window, surface: CompositionSurfaceId) {
    let scene_len = window.next_frame.scene.len();
    window
        .next_frame
        .fast_composition_starts
        .switch_to(surface, scene_len);
}

/// What a view built again on its own, inside a view drawn from last frame,
/// was drawn on, put back for it by [`enter_gap`], and what [`leave_gap`]
/// restores after it.
pub(crate) enum GapSurface {
    /// Nothing was put back.
    Kept,
    /// It is prepainted under its surface; the input scope before it.
    Input(Option<CompositionSurfaceId>),
    /// It is painted onto its surface; the surface before it.
    Paint(CompositionSurfaceId),
}

/// Puts back `surface`, the surface a view was drawn on last frame, for the
/// view built again on its own where it was. What chose it, a
/// [`Window::with_composition_surface`] around the view, is drawn from last
/// frame and does not run again, so the view would otherwise take its input
/// regions and paint to whatever surface the frame is on there.
pub(crate) fn enter_gap(window: &mut Window, surface: Option<CompositionSurfaceId>) -> GapSurface {
    let Some(surface) = surface else {
        return GapSurface::Kept;
    };
    if window.fast_layers.painting.is_some() {
        return GapSurface::Kept;
    }
    if window.invalidator.inner.borrow().draw_phase == crate::window::DrawPhase::Paint {
        let Some(previous) = window.next_frame.fast_composition_starts.current() else {
            return GapSurface::Kept;
        };
        switch_surface(window, surface);
        return GapSurface::Paint(previous);
    }
    GapSurface::Input(
        window
            .next_frame
            .fast_composition_input
            .scope
            .replace(surface),
    )
}

/// Restores what [`enter_gap`] put back.
pub(crate) fn leave_gap(window: &mut Window, surface: GapSurface) {
    match surface {
        GapSurface::Kept => {}
        GapSurface::Input(previous) => window.next_frame.fast_composition_input.scope = previous,
        GapSurface::Paint(previous) => switch_surface(window, previous),
    }
}

/// Stacks what the root view positions, as it prepaints, below the overlay
/// surface.
pub(crate) fn begin_base_prepaint(window: &mut Window) {
    crate::fast::beyond_window::begin_frame(window);
    begin_input(window, false);
}

/// Stacks what deferred and window-level draws position, as they prepaint,
/// above the overlay surface.
pub(crate) fn begin_overlay_prepaint(window: &mut Window) {
    begin_input(window, true);
}

/// Paints what follows, the root view, onto the base surface.
pub(crate) fn begin_base(window: &mut Window) {
    let state = window.fast_composition.0.borrow();
    state.prepainting.set(None);
    let surface = state.base_surface;
    drop(state);
    switch_surface(window, surface);
}

/// Moves each root native surface whose host changed surface to that
/// surface's side of the overlay surface.
fn restack_native_surfaces(state: &mut WindowCompositionState) -> Result<()> {
    let overlay = state.overlay_surface;
    for (id, surface) in &state.platform_surfaces {
        if !surface.restack.replace(false) || state.tree.parent(*id)?.is_some() {
            continue;
        }
        match surface.host.get() {
            Host::Base => state.tree.place_below(*id, overlay)?,
            Host::Overlay => state.tree.place_above(*id, overlay)?,
        }
    }
    Ok(())
}

/// Paints what follows, deferred and window-level draws, onto the overlay
/// surface.
pub(crate) fn begin_overlay(window: &mut Window) {
    let surface = window.fast_composition.0.borrow().overlay_surface;
    switch_surface(window, surface);
}

/// Carries the surface switches last frame made within `range` into the
/// frame being drawn, as [`Window::reuse_paint`] replays its scene, and
/// leaves painting on the surface it was on before.
pub(crate) fn reuse_starts(window: &mut Window, range: &Range<PaintIndex>) {
    crate::fast::beyond_window::bands::reuse_paint(window, range);
    let scenes = range.start.scene_index..range.end.scene_index;
    let starts = &window.rendered_frame.fast_composition_starts.0;
    let first = starts.partition_point(|(_, start)| *start < scenes.start);
    let last = starts.partition_point(|(_, start)| *start < scenes.end);
    if first == last {
        return;
    }
    let Some(surface) = window.next_frame.fast_composition_starts.current() else {
        return;
    };
    let offset = window.next_frame.scene.len();
    for index in first..last {
        let (reused, start) = window.rendered_frame.fast_composition_starts.0[index];
        window
            .next_frame
            .fast_composition_starts
            .switch_to(reused, start - scenes.start + offset);
    }
    let end = offset + scenes.len();
    window
        .next_frame
        .fast_composition_starts
        .switch_to(surface, end);
}

// Host changes must reach input ownership before the frame's hit test.
fn synchronize_geometry(window: &mut Window) {
    let state = window.fast_composition.0.clone();
    if !state.borrow().enabled {
        return;
    }
    if state.borrow().geometry_dirty.get() {
        if let Err(error) = restack_native_surfaces(&mut state.borrow_mut()) {
            log::error!("restacking native composition surfaces: {error:#}");
        }
        let composition = WindowComposition {
            platform_window: window.platform_window.as_ref(),
            state,
        };
        if let Err(error) = composition.synchronize_platform_order() {
            log::error!("updating window composition geometry: {error:#}");
        }
    }
}

/// Reorder only scenes that return to the base after painting the overlay.
/// The common base-then-overlay scene can be presented without copying it.
fn ordered_plain_scene(
    state: &WindowCompositionState,
    starts: &[(CompositionSurfaceId, usize)],
    scene: &Scene,
    popups: Option<&[Range<usize>]>,
) -> Result<Option<Scene>> {
    let mut seen_overlay = false;
    let mut out_of_order = false;
    for (index, &(surface, start)) in starts.iter().enumerate() {
        let end = starts.get(index + 1).map_or(scene.len(), |(_, end)| *end);
        if start >= end {
            continue;
        }
        if surface == state.overlay_surface {
            seen_overlay = true;
        } else if surface == state.base_surface && seen_overlay {
            out_of_order = true;
            break;
        }
    }
    if !out_of_order {
        return Ok(None);
    }
    let mut layers = composed_scene_layers(&state.tree, starts, scene.len())?;
    if let Some(popups) = popups {
        crate::fast::beyond_window::present::leave_out(&mut layers, popups);
    }
    let mut ordered = Scene::default();
    for layer in layers {
        for range in layer.ranges {
            ordered.replay_balanced(range, scene)?;
        }
    }
    ordered.finish();
    Ok(Some(ordered))
}

/// Presents the frame last drawn: on its one surface, or split along the
/// composition tree while the window composes around another surface. The
/// popups the frame draws beyond the window are presented first, and the
/// window draws the rest.
pub(crate) fn present(window: &mut Window) {
    let popups = crate::fast::beyond_window::present::present_popups(window);
    let Some(popups) = popups else {
        present_window(window, None);
        return;
    };
    let tails = crate::fast::beyond_window::bands::split_tails(&mut window.rendered_frame.scene);
    present_window(window, Some(&popups));
    crate::fast::beyond_window::bands::restore_tails(&mut window.rendered_frame.scene, tails);
}

/// Presents the frame on the window, leaving out the operations `popups`.
fn present_window(window: &mut Window, popups: Option<&[Range<usize>]>) {
    let state = window.fast_composition.0.clone();
    let splits = {
        let state = state.borrow();
        state.enabled && state.splits()
    };
    if !splits {
        let frame = &window.rendered_frame;
        let ordered = if state.borrow().enabled {
            ordered_plain_scene(
                &state.borrow(),
                &frame.fast_composition_starts.0,
                &frame.scene,
                popups,
            )
            .log_err()
            .flatten()
        } else {
            None
        };
        window
            .platform_window
            .draw(ordered.as_ref().unwrap_or(&frame.scene));
        return;
    }
    synchronize_geometry(window);
    let state = state.borrow();
    let scene = &window.rendered_frame.scene;
    let mut layers = composed_scene_layers(
        &state.tree,
        &window.rendered_frame.fast_composition_starts.0,
        scene.len(),
    )
    .unwrap_or_else(|error| {
        log::error!("invalid window composition scene: {error:#}");
        vec![ComposedSceneLayer {
            surface: state.base_surface,
            ranges: vec![0..scene.len()],
        }]
    });
    drop(state);
    if let Some(popups) = popups {
        crate::fast::beyond_window::present::leave_out(&mut layers, popups);
    }
    window.platform_window.draw_composed(ComposedScene::new(
        scene,
        layers,
        &window.rendered_frame.fast_composition_input,
    ));
}

/// Visibility and ancestor clips come from the existing managed surface tree.
fn input_bounds(
    state: &WindowCompositionState,
    surface: CompositionSurfaceId,
    mut bounds: Bounds<Pixels>,
    scale: f32,
) -> Option<Bounds<Pixels>> {
    let mut current = Some(surface);
    while let Some(id) = current {
        state.tree.kind(id).ok()?;
        if state.visible.get(&id).is_some_and(|visible| !visible.get()) {
            return None;
        }
        if let Some(native) = state.platform_surfaces.get(&id) {
            bounds = bounds.intersect(&native.bounds().to_pixels(scale));
        }
        current = state.tree.parent(id).ok()?;
    }
    (!bounds.is_empty()).then_some(bounds)
}

fn visible_surface(state: &WindowCompositionState, surface: CompositionSurfaceId) -> bool {
    let mut current = Some(surface);
    while let Some(id) = current {
        if state.tree.kind(id).is_err() || state.visible.get(&id).is_some_and(|v| !v.get()) {
            return false;
        }
        current = state.tree.parent(id).ok().flatten();
    }
    true
}

fn native_target(window: &Window, scroll: bool) -> Option<CompositionSurfaceId> {
    let state = window.fast_composition.0.borrow();
    if !state.enabled || state.platform_surfaces.is_empty() {
        return None;
    }
    if !scroll {
        if let Some(captured) = state
            .pointer_capture
            .filter(|id| visible_surface(&state, *id))
        {
            return Some(captured);
        }
    }
    let point = window.mouse_position;
    for surface in state.input_order.iter().rev().copied() {
        if !visible_surface(&state, surface) {
            continue;
        }
        if let Some(native) = state.platform_surfaces.get(&surface) {
            if input_bounds(
                &state,
                surface,
                native.bounds().to_pixels(window.scale_factor()),
                window.scale_factor(),
            )
            .is_some_and(|bounds| bounds.contains(&point))
            {
                return Some(surface);
            }
        } else if let Some(regions) = window
            .rendered_frame
            .fast_composition_input
            .hitboxes
            .get(&surface)
        {
            if regions.iter().rev().any(|hitbox| {
                hitbox.bounds.contains(&point)
                    && (!scroll || hitbox.behavior == HitboxBehavior::BlockMouse)
            }) {
                return None;
            }
        }
    }
    None
}

/// OS-directed native events still run GPUI capture, but cannot activate
/// unrelated GPUI widgets underneath the native view.
fn native_mouse(window: &Window, event: &dyn Any) -> bool {
    if window.captured_hitbox.is_some() {
        let state = window.fast_composition.0.borrow();
        return state
            .pointer_capture
            .is_some_and(|id| visible_surface(&state, id));
    }
    if event
        .downcast_ref::<MouseMoveEvent>()
        .is_some_and(|event| event.pressed_button.is_some())
        && window.fast_composition.0.borrow().pointer_capture.is_none()
    {
        return false;
    }
    native_target(window, false).is_some()
}

pub(crate) fn bubble_mouse(window: &Window, event: &dyn Any, cx: &crate::App) -> bool {
    cx.propagate_event && (cx.has_active_drag() || !native_mouse(window, event))
}

pub(crate) fn event_target(window: &Window, event: &PlatformInput) -> Option<CompositionSurfaceId> {
    if !matches!(
        event,
        PlatformInput::MouseDown(_)
            | PlatformInput::MouseUp(_)
            | PlatformInput::MouseMove(_)
            | PlatformInput::Scroll(_)
    ) {
        return None;
    }
    let scroll = matches!(event, PlatformInput::Scroll(_));
    if !scroll {
        let state = window.fast_composition.0.borrow();
        if let Some(captured) = state.pointer_capture {
            return visible_surface(&state, captured).then_some(captured);
        }
    }
    if window.captured_hitbox.is_some() || matches!(event, PlatformInput::MouseUp(_)) {
        return None;
    }
    if matches!(
        event,
        PlatformInput::MouseMove(MouseMoveEvent {
            pressed_button: Some(_),
            ..
        })
    ) && window.fast_composition.0.borrow().pointer_capture.is_none()
    {
        return None;
    }
    native_target(window, scroll)
}

/// Called after the existing dispatcher; windowless producers get one delivery,
/// while OS-managed views continue through the platform's original event path.
pub(crate) fn dispatch_native(
    window: &mut Window,
    event: &PlatformInput,
    target: Option<CompositionSurfaceId>,
    propagate: &mut bool,
) {
    let pointer = matches!(
        event,
        PlatformInput::MouseDown(_)
            | PlatformInput::MouseUp(_)
            | PlatformInput::MouseMove(_)
            | PlatformInput::MouseExited(_)
            | PlatformInput::Scroll(_)
    );
    if !pointer || !window.fast_composition.0.borrow().enabled {
        return;
    }
    let target = target.filter(|id| visible_surface(&window.fast_composition.0.borrow(), *id));
    let (handler, leave) = {
        let mut state = window.fast_composition.0.borrow_mut();
        let leave = if matches!(
            event,
            PlatformInput::MouseMove(_) | PlatformInput::MouseExited(_)
        ) {
            let current = if matches!(event, PlatformInput::MouseExited(_)) {
                None
            } else {
                target
            };
            let previous = std::mem::replace(&mut state.hovered_native, current);
            previous
                .filter(|old| Some(*old) != current)
                .and_then(|id| state.input_handlers.get(&id).cloned())
        } else {
            None
        };
        if *propagate && !window.default_prevented {
            if let PlatformInput::MouseDown(down) = event {
                if let Some(id) = target {
                    state.pointer_capture = Some(id);
                    if !state.pressed_buttons.contains(&down.button) {
                        state.pressed_buttons.push(down.button);
                    }
                }
            }
        }
        let owned_release = matches!(event, PlatformInput::MouseUp(_))
            && target.is_some()
            && state.pointer_capture == target;
        let handler = if (*propagate && !window.default_prevented) || owned_release {
            target.and_then(|id| state.input_handlers.get(&id).cloned())
        } else {
            None
        };
        if let PlatformInput::MouseUp(up) = event {
            // A single press ends even if platform normalization changed its button
            // (AppKit ctrl-click with Control released before mouse-up).
            if state.pressed_buttons.len() == 1 {
                state.pressed_buttons.clear();
            } else {
                state.pressed_buttons.retain(|button| *button != up.button);
            }
            if state.pressed_buttons.is_empty() {
                state.pointer_capture = None;
            }
        }
        (handler, leave)
    };
    if let Some(leave) = leave {
        let (position, pressed_button, modifiers) = match event {
            PlatformInput::MouseMove(event) => {
                (event.position, event.pressed_button, event.modifiers)
            }
            PlatformInput::MouseExited(event) => {
                (event.position, event.pressed_button, event.modifiers)
            }
            _ => unreachable!(),
        };
        leave.borrow_mut()(&PlatformInput::MouseExited(MouseExitEvent {
            position,
            pressed_button,
            modifiers,
        }));
    }
    if let Some(handler) = handler {
        let result = handler.borrow_mut()(event);
        *propagate &= result.propagate;
        window.default_prevented |= result.default_prevented;
    }
}
