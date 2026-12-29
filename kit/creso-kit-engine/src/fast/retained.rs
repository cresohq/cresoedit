// Modified by Longbridge for gpui-fast.
// Modified for creso-kit; see kit/ORIGIN.md.
//! Subtrees drawn again from what they drew on the last frame.
//!
//! Views and cached views are retained subtrees. Each one drawn in a
//! frame leaves a record there: where its hitboxes, dispatch nodes, listeners
//! and primitives went, what it read while it was built, the hovers it was
//! painted by and the layout nodes it holds. On the next frame, a subtree
//! whose record says nothing it depends on has changed is drawn again by
//! copying those stretches of the last frame instead of building, laying out,
//! prepainting and painting it.
//!
//! The records live in the frame rather than in element state because the
//! stretches they point to belong to one frame. A subtree drawn again from
//! last frame is not visited, so the records of subtrees nested in it would
//! otherwise keep pointing into the frame they were last visited in. Instead,
//! drawing a subtree again copies its record and the records nested in it,
//! shifted to where the copy landed, so that any of them can be drawn again
//! on its own later, when what is around it has to be built.

use crate::fast::dependencies::{
    DependencyRecording, RecordedDependencies, RenderDependencies, StateReadSpan,
};
use crate::fast::splice::{Prebuilt, Rebuild, Splice, SplicedPrepaint};
use crate::window::{PaintIndex, PrepaintStateIndex};
use crate::{
    AnyElement, App, AvailableSpace, Bounds, ContentMask, ElementId, EntityId, GlobalElementId,
    HitboxId, LayoutId, Pixels, PlatformInputHandler, Size, Style, TextStyle, View, ViewElement,
    Window,
};
use gpui_util::collections::{FxHashMap, FxHashSet};
use refineable::Refineable;
use smallvec::SmallVec;
use std::{any::TypeId, cell::RefCell, mem, ops::Range, rc::Rc};

mod view;

pub(crate) use view::{
    ViewLayoutState, ViewPrepaint, ViewPrepaintState, cached_layout_state, paint_view,
    prepaint_view, request_view_layout,
};

/// Starts drawing a window's roots: its phase timing, and the views marked
/// dirty for what they read. See [`Window::mark_changed_retained_views_dirty`].
#[inline(always)]
pub(crate) fn begin_frame(window: &mut Window, cx: &App) {
    window.fast_layout.phase_times.begin();
    crate::fast::a11y::new_frame(window);
    let font_generation = window.text_system.layout_index().font_generation;
    if window
        .retained_state
        .font_generation
        .replace(font_generation)
        .is_some_and(|previous| previous != font_generation)
    {
        window.refreshing = true;
        window.fast_layers.layers.clear();
    }
    window.mark_changed_retained_views_dirty(cx);
}

/// Prepares `window` for an element drawn outside of its frames, as
/// [`crate::VisualTestContext::draw`] draws one. What tells retained subtrees
/// what changed since they were drawn is the window's frames, so nothing is
/// drawn again from an earlier frame.
#[cfg(any(test, feature = "test-support"))]
#[inline(always)]
pub(crate) fn draw_outside_frames(window: &mut Window) {
    window.refreshing = true;
}

/// Forwarded to by `Window::draw` as it hands the platform this frame's input
/// handler.
pub(crate) fn note_installed_input_handler(window: &mut Window, handler: &PlatformInputHandler) {
    window.retained_state.installed_input_focus = Some(handler.focus_id());
}

/// Forwarded to by `Window::draw` as it takes back the input handler it gave
/// the platform. A view drawn again from last frame hands the platform that
/// handler again, which is only right if it is the one GPUI gave it: when
/// the platform hands back another, nothing is drawn again from last frame,
/// so the views that paint input handlers paint them anew.
pub(crate) fn note_restored_input_handler(window: &mut Window, handler: &PlatformInputHandler) {
    if window.retained_state.installed_input_focus != Some(handler.focus_id()) {
        window.refreshing = true;
    }
}

/// The retained subtrees being prepainted right now, for something deferred
/// from them to be counted as theirs.
#[inline(always)]
pub(crate) fn enclosing_retained(window: &Window) -> EnclosingRetained {
    window.next_frame.retained.open_records()
}

/// The retained subtrees drawn in one frame, in the order they began
/// prepainting, which puts a subtree's nested subtrees right after it.
#[derive(Default)]
pub(crate) struct RetainedSubtrees {
    pub(crate) records: Vec<RetainedSubtree>,
    pub(crate) by_id: FxHashMap<GlobalElementId, usize>,
    /// The records whose prepaint is under way, innermost last.
    pub(crate) open: Vec<usize>,
    pub(crate) reused_any: bool,
}

pub(crate) struct RetainedSubtree {
    pub(crate) id: GlobalElementId,
    pub(crate) prepaint_range: Range<PrepaintStateIndex>,
    pub(crate) paint_range: Range<PaintIndex>,
    pub(crate) paint: PaintStatus,
    /// How many of the records following this one are nested inside it.
    pub(crate) nested: usize,
    pub(crate) context: Rc<RetainedContext>,
    /// Everything the subtree read, the subtrees nested in it included.
    pub(crate) dependencies: RenderDependencies,
    /// What the subtree read itself, outside the subtrees nested in it. While
    /// none of it changed, the subtree can be drawn again around nested
    /// subtrees that are built again. See [`crate::fast::splice`].
    pub(crate) own_dependencies: RenderDependencies,
    /// The scroll offsets the subtree's render read itself, outside nested
    /// subtrees, when it was rendered: unlike offsets read while it was
    /// prepainted or painted, they shape the elements it built, a scroll
    /// container's content included. `None` when it was laid out without
    /// being rendered. See [`crate::fast::layers::invalidate`].
    pub(crate) render_offset_reads: Option<crate::fast::layers::invalidate::OffsetReads>,
    /// What the subtree's view read itself while its `render` ran, before
    /// the elements it built were laid out: unlike what they read as they
    /// are laid out, prepainted or painted, it shapes the closures its render
    /// handed its elements, such as a list's row renderer. `None` when the
    /// view was not rendered.
    pub(crate) render_dependencies: Option<RenderDependencies>,
    /// The hovers the subtree was painted by, nested subtrees included.
    pub(crate) hover_dependencies: Rc<[(HitboxId, bool)]>,
    /// The hovers it was painted by itself, outside nested subtrees.
    pub(crate) own_hovers: Rc<[(HitboxId, bool)]>,
    /// The layout nodes the subtree claimed while it was prepainted, list
    /// items for instance, kept while it is drawn again so that building it
    /// again finds them.
    pub(crate) layout_keys: Rc<[u64]>,
    pub(crate) layout: Option<Rc<RetainedLayout>>,
    /// How to build this subtree again on its own, where it was, when the
    /// subtree around it is drawn from last frame.
    pub(crate) rebuild: Option<Rc<Rebuild>>,
}

impl RetainedSubtree {
    /// Whether the subtree is a cached view ([`crate::Entity::cached`]).
    pub(crate) fn is_cached(&self) -> bool {
        self.rebuild
            .as_ref()
            .is_some_and(|rebuild| rebuild.is_cached())
    }
}

pub(crate) enum PaintStatus {
    /// Not painted, so `paint_range` means nothing.
    Unpainted,
    /// Painted this frame into `paint_range`. When that was drawn from last
    /// frame, `source` is where it started there, for the records copied
    /// along with it to shift their own ranges by.
    Painted { source: Option<PaintIndex> },
    /// Copied along with the subtree at `anchor` and still holding last
    /// frame's `paint_range`, which is shifted once that one is painted.
    Pending { anchor: usize },
}

/// What a subtree's prepaint and paint depended on besides what it read: the
/// place it was drawn in and what it inherited there.
#[derive(Clone, PartialEq)]
pub(crate) struct RetainedContext {
    /// The popup band it was drawn in (`fast::beyond_window::bands`).
    pub(crate) popup_band: u32,
    pub(crate) bounds: Bounds<Pixels>,
    /// The element offset it was prepainted under, which the bounds of what
    /// it laid out are shifted by: equal bounds under another offset (an
    /// anchored element moved to stay in the window, say) put the layout
    /// nodes of the views nested in it, and how to build them again on their
    /// own, somewhere else.
    pub(crate) element_offset: crate::Point<Pixels>,
    pub(crate) content_mask: ContentMask<Pixels>,
    pub(crate) text_style: TextStyle,
    /// The rem size it was drawn with (upstream keys a cached view on it too).
    pub(crate) rem_size: Pixels,
    pub(crate) opacity: f32,
}

/// What it takes to lay a view out as it was laid out last frame without
/// building it: the view is laid out by its content, so its layout is only
/// known from the nodes its content left.
pub(crate) struct RetainedLayout {
    /// The node its content is laid out at.
    pub(crate) root: LayoutId,
    /// Every node its content claimed while its layout was requested.
    pub(crate) keys: Vec<u64>,
    /// The element states its content used while its layout was requested,
    /// kept for as long as it is not built.
    pub(crate) element_states: Vec<(GlobalElementId, TypeId)>,
    pub(crate) text_style: TextStyle,
    pub(crate) rem_size: Pixels,
    /// The layout key of the element the view hangs off, which keys the
    /// view's own node, when it was laid out in the request-layout walk.
    pub(crate) parent_layout_key: Option<u64>,
}

/// A layout request being recorded as a [`RetainedLayout`].
pub(crate) struct RetainedLayoutRecording {
    keys: usize,
    transient: usize,
    element_states: usize,
    dependencies: DependencyRecording,
    text_style: TextStyle,
    rem_size: Pixels,
    parent_layout_key: Option<u64>,
    /// What the view read while its `render` ran. See
    /// [`RetainedLayoutRecording::rendered`].
    render: Option<RenderDependencies>,
}

impl RetainedLayoutRecording {
    /// Notes that the view whose layout request this records has rendered,
    /// before the elements it built are laid out.
    pub(crate) fn rendered(&mut self, cx: &mut App) {
        self.render = Some(cx.dependencies_so_far(&self.dependencies));
    }
}

impl RetainedRecording {
    /// What the view this records the prepaint of read while its `render`
    /// ran, taken as `render` returns.
    pub(crate) fn rendered(&self, cx: &mut App) -> RenderDependencies {
        cx.dependencies_so_far(&self.dependencies)
    }
}

/// A retained subtree being prepainted. See [`Window::begin_retained`].
pub(crate) struct RetainedRecording {
    index: Option<usize>,
    dependencies: DependencyRecording,
    layout_keys: usize,
}

/// A retained subtree being painted. See [`Window::begin_retained_paint`].
pub(crate) struct RetainedPaintRecording {
    index: Option<usize>,
    start: PaintIndex,
    hovers_start: usize,
    dependencies: DependencyRecording,
}

/// A retained subtree whose paint is under way: where its hovers start, and
/// the stretches of them its nested subtrees added.
pub(crate) struct OpenPaint {
    pub(crate) nested: Vec<Range<usize>>,
}

/// A window's state for drawing retained subtrees again, besides the records
/// its frames hold.
pub(crate) struct RetainedState {
    /// The retained subtrees being built or painted, innermost last. An
    /// interaction inside one, a hover or a scroll, marks all of them to be
    /// built again.
    pub(crate) subtree_stack: Vec<GlobalElementId>,
    /// Reusable subtrees that an interaction inside them changed since they
    /// were drawn.
    pub(crate) dirty_subtrees: FxHashSet<GlobalElementId>,
    /// Reusable subtrees found out of date too late in a frame to build them
    /// again, which become [`RetainedState::dirty_subtrees`] for the next one.
    pub(crate) subtrees_dirty_next_frame: FxHashSet<GlobalElementId>,
    /// Whether each hitbox whose hover a retained subtree was painted by was
    /// hovered then, in painting order. A subtree keeps the stretch it
    /// added and is built again once any of them is hovered differently.
    pub(crate) hover_dependencies: Vec<(HitboxId, bool)>,
    /// Hovers read through [`HitboxId::is_hovered`], which only has the window
    /// to read, since `hover_dependencies` last took them in. See
    /// [`note_hover_read`].
    pub(crate) hover_reads: RefCell<Vec<(HitboxId, bool)>>,
    /// For each retained subtree being painted, innermost last, the stretches
    /// of `hover_dependencies` its nested subtrees added.
    pub(crate) open_paints: Vec<OpenPaint>,
    /// Views built for a splice that did not happen, for their elements to
    /// take over. See [`Window::take_prebuilt`].
    pub(crate) prebuilt: FxHashMap<GlobalElementId, crate::fast::splice::PrebuiltGap>,
    /// Every entity notified since the last frame was drawn, views or not. A
    /// retained subtree that read any of them is built again.
    pub(crate) notified_entities: FxHashSet<EntityId>,
    /// Whether a view that was not notified since the last frame, and read
    /// nothing that was, is drawn again from what it drew then. See
    /// [`Window::set_view_retention`].
    pub(crate) view_retention: bool,
    /// Records reads of the pointer and modifier keys while views are drawn.
    pub(crate) ambient_reads: crate::fast::dependencies::AmbientReads,
    /// Room to sort out the layout keys a spliced view keeps, kept from one
    /// splice to the next. See [`crate::fast::splice`].
    pub(crate) splice_keys: FxHashSet<u64>,
    /// A splice may retry prepaint, so its replay must leave the source intact.
    pub(crate) retryable_splice: bool,
    /// Layer changes in retryable prepaint, in order. A nested splice
    /// checkpoints the same log so its caller can undo a successful carry.
    pub(crate) splice_layer_undo: Vec<crate::fast::layers::reuse::UndoPrepaint>,
    /// Where in the write generation each view rendered this frame began to
    /// render: what it writes from then on is part of building it, not a
    /// change of what it read. See [`note_rendering`].
    pub(crate) rendering_since: FxHashMap<EntityId, u64>,
    /// The writes each view rendered this frame made in its `render` the
    /// last time it ran, `start..end` in the write generation: what it
    /// handed the elements it built, rather than what they wrote as they
    /// were laid out. See [`note_rendered`].
    pub(crate) render_writes: FxHashMap<EntityId, Range<u64>>,
    /// The focus of the input handler last given to the platform window, if
    /// one was. See [`note_restored_input_handler`].
    pub(crate) installed_input_focus: Option<Option<crate::FocusId>>,
    /// The text system's font generation at the start of the last frame drawn.
    /// When [`crate::TextSystem::add_fonts`] bumps it, retained subtrees and
    /// scroll layers cannot be reused from earlier frames.
    pub(crate) font_generation: Option<usize>,
    /// Per-focus-id version counters so moving focus only
    /// rebuilds retained subtrees whose own focus state changed.
    focus_versions: RefCell<FxHashMap<crate::FocusId, crate::fast::dependencies::StateVersion>>,
    /// The same for `contains_focused` alone, whose answer
    /// also changes when an unmoved focus gets other handles around it.
    focus_path_versions:
        RefCell<FxHashMap<crate::FocusId, crate::fast::dependencies::StateVersion>>,
}

impl RetainedState {
    pub(crate) fn new(cx: &App) -> Self {
        RetainedState {
            ambient_reads: cx.ambient_reads(),
            subtree_stack: Vec::new(),
            dirty_subtrees: FxHashSet::default(),
            subtrees_dirty_next_frame: FxHashSet::default(),
            hover_dependencies: Vec::new(),
            hover_reads: RefCell::new(Vec::new()),
            open_paints: Vec::new(),
            prebuilt: FxHashMap::default(),
            notified_entities: FxHashSet::default(),
            view_retention: std::env::var("GPUI_VIEW_RETENTION").map_or(true, |value| value != "0"),
            splice_keys: FxHashSet::default(),
            retryable_splice: false,
            splice_layer_undo: Vec::new(),
            rendering_since: FxHashMap::default(),
            render_writes: FxHashMap::default(),
            installed_input_focus: None,
            font_generation: None,
            focus_versions: RefCell::new(FxHashMap::default()),
            focus_path_versions: RefCell::new(FxHashMap::default()),
        }
    }

    /// Returns the version counter for `id`.
    pub(crate) fn focus_version(
        &self,
        id: crate::FocusId,
    ) -> crate::fast::dependencies::StateVersion {
        self.focus_versions
            .borrow_mut()
            .entry(id)
            .or_default()
            .clone()
    }

    /// Returns the version counter for whether `id` contains
    /// a focus that has not moved.
    pub(crate) fn focus_path_version(
        &self,
        id: crate::FocusId,
    ) -> crate::fast::dependencies::StateVersion {
        self.focus_path_versions
            .borrow_mut()
            .entry(id)
            .or_default()
            .clone()
    }

    /// Bumps the version of every focus id whose `is_focused`
    /// or `contains_focused` result may have changed when focus moved from `old`
    /// (`old_path`) to `new` (`new_path`).
    pub(crate) fn note_focus_changed(
        &self,
        old: Option<crate::FocusId>,
        new: Option<crate::FocusId>,
        old_path: &[crate::FocusId],
        new_path: &[crate::FocusId],
    ) {
        let mut versions = self.focus_versions.borrow_mut();
        if let Some(id) = old
            && let Some(version) = versions.get(&id)
        {
            version.bump();
        }
        if let Some(id) = new
            && new != old
            && let Some(version) = versions.get(&id)
        {
            version.bump();
        }
        for &id in old_path {
            if Some(id) != old
                && Some(id) != new
                && !new_path.contains(&id)
                && let Some(version) = versions.get(&id)
            {
                version.bump();
            }
        }
        for &id in new_path {
            if Some(id) != old
                && Some(id) != new
                && !old_path.contains(&id)
                && let Some(version) = versions.get(&id)
            {
                version.bump();
            }
        }
        if versions.len() > 256 {
            versions.retain(|_, version| !version.is_unshared());
        }
    }

    /// Bumps the version of every focus id that contains
    /// `focus` in only one of the dispatch trees of the last frame (`drawn`)
    /// and of the frame just drawn (`path`). `contains_focused` was answered
    /// from the last frame's tree while this one was built.
    pub(crate) fn note_focus_path_changed(
        &self,
        focus: crate::FocusId,
        drawn: &[crate::FocusId],
        path: &[crate::FocusId],
    ) {
        let mut versions = self.focus_path_versions.borrow_mut();
        if versions.len() > 256 {
            versions.retain(|_, version| !version.is_unshared());
        }
        if drawn == path {
            return;
        }
        let lost = drawn.iter().filter(|id| !path.contains(id));
        let gained = path.iter().filter(|id| !drawn.contains(id));
        for id in lost.chain(gained).filter(|id| **id != focus) {
            if let Some(version) = versions.get(id) {
                version.bump();
            }
        }
    }

    /// Notes the entities notified since the last frame was drawn, replacing
    /// those noted then.
    pub(crate) fn note_notified(&mut self, entities: &FxHashSet<EntityId>) {
        self.notified_entities.clear();
        self.notified_entities.extend(entities.iter().copied());
    }
}

/// The retained subtrees, as indices into this frame's records, that were
/// being drawn when something was deferred. What drawing it reads and the
/// hovers it is painted by are theirs too, though it is drawn after them.
#[derive(Clone, Default)]
pub(crate) struct EnclosingRetained(SmallVec<[usize; 4]>);

/// Something deferred from retained subtrees being drawn. See
/// [`begin_deferred_prepaint`].
pub(crate) struct DeferredRetainedRecording {
    enclosing: EnclosingRetained,
    dependencies: DependencyRecording,
    /// Where the hovers it is painted by start, when it is being painted.
    hovers_start: Option<usize>,
}

impl PrepaintStateIndex {
    /// This index, taken from a range that started at `from`, as it falls in
    /// a copy of that range starting at `to`.
    pub(crate) fn shifted(&self, from: &Self, to: &Self) -> Self {
        PrepaintStateIndex {
            hitboxes_index: self.hitboxes_index - from.hitboxes_index + to.hitboxes_index,
            tooltips_index: self.tooltips_index - from.tooltips_index + to.tooltips_index,
            deferred_draws_index: self.deferred_draws_index - from.deferred_draws_index
                + to.deferred_draws_index,
            dispatch_tree_index: self.dispatch_tree_index - from.dispatch_tree_index
                + to.dispatch_tree_index,
            accessed_element_states_index: self.accessed_element_states_index
                - from.accessed_element_states_index
                + to.accessed_element_states_index,
            line_layout_index: self
                .line_layout_index
                .shifted(&from.line_layout_index, &to.line_layout_index),
            fast_a11y_index: self.fast_a11y_index - from.fast_a11y_index + to.fast_a11y_index,
        }
    }
}

/// Whether two indices stand at the same place in each of a frame's lists.
impl PartialEq for PrepaintStateIndex {
    fn eq(&self, other: &Self) -> bool {
        // Destructured, so that a field upstream adds can't be missed here.
        let PrepaintStateIndex {
            hitboxes_index,
            tooltips_index,
            deferred_draws_index,
            dispatch_tree_index,
            accessed_element_states_index,
            line_layout_index,
            fast_a11y_index,
        } = self;
        *fast_a11y_index == other.fast_a11y_index
            && *hitboxes_index == other.hitboxes_index
            && *tooltips_index == other.tooltips_index
            && *deferred_draws_index == other.deferred_draws_index
            && *dispatch_tree_index == other.dispatch_tree_index
            && *accessed_element_states_index == other.accessed_element_states_index
            && *line_layout_index == other.line_layout_index
    }
}

/// Whether two indices stand at the same place in each of a frame's lists.
impl PartialEq for PaintIndex {
    fn eq(&self, other: &Self) -> bool {
        let PaintIndex {
            scene_index,
            #[cfg(any(test, feature = "test-support"))]
            debug_bounds_index,
            fast,
            mouse_listeners_index,
            input_handlers_index,
            cursor_styles_index,
            accessed_element_states_index,
            tab_handle_index,
            line_layout_index,
            painted_images_index,
        } = self;
        *fast == other.fast
            && *painted_images_index == other.painted_images_index
            && *scene_index == other.scene_index
            && *mouse_listeners_index == other.mouse_listeners_index
            && *input_handlers_index == other.input_handlers_index
            && *cursor_styles_index == other.cursor_styles_index
            && *accessed_element_states_index == other.accessed_element_states_index
            && *tab_handle_index == other.tab_handle_index
            && *line_layout_index == other.line_layout_index
            && {
                #[cfg(any(test, feature = "test-support"))]
                let same = *debug_bounds_index == other.debug_bounds_index;
                #[cfg(not(any(test, feature = "test-support")))]
                let same = true;
                same
            }
    }
}

impl PaintIndex {
    /// See [`PrepaintStateIndex::shifted`].
    pub(crate) fn shifted(&self, from: &Self, to: &Self) -> Self {
        PaintIndex {
            scene_index: self.scene_index - from.scene_index + to.scene_index,
            #[cfg(any(test, feature = "test-support"))]
            debug_bounds_index: self.debug_bounds_index - from.debug_bounds_index
                + to.debug_bounds_index,
            fast: FastPaintIndex {
                window_control_hitboxes: self.fast.window_control_hitboxes
                    - from.fast.window_control_hitboxes
                    + to.fast.window_control_hitboxes,
                a11y_actions: self.fast.a11y_actions - from.fast.a11y_actions
                    + to.fast.a11y_actions,
            },
            mouse_listeners_index: self.mouse_listeners_index - from.mouse_listeners_index
                + to.mouse_listeners_index,
            input_handlers_index: self.input_handlers_index - from.input_handlers_index
                + to.input_handlers_index,
            cursor_styles_index: self.cursor_styles_index - from.cursor_styles_index
                + to.cursor_styles_index,
            accessed_element_states_index: self.accessed_element_states_index
                - from.accessed_element_states_index
                + to.accessed_element_states_index,
            tab_handle_index: self.tab_handle_index - from.tab_handle_index + to.tab_handle_index,
            line_layout_index: self
                .line_layout_index
                .shifted(&from.line_layout_index, &to.line_layout_index),
            painted_images_index: self.painted_images_index - from.painted_images_index
                + to.painted_images_index,
        }
    }
}

impl RetainedSubtrees {
    pub(crate) fn clear(&mut self) {
        self.records.clear();
        self.by_id.clear();
        self.open.clear();
        self.reused_any = false;
    }

    /// Whether any subtree was drawn from last frame.
    #[cfg(test)]
    pub(crate) fn reused_any(&self) -> bool {
        self.reused_any
    }

    /// The painted record `id` left, if any.
    pub(crate) fn find(&self, id: &GlobalElementId) -> Option<usize> {
        let index = *self.by_id.get(id)?;
        matches!(self.records[index].paint, PaintStatus::Painted { .. }).then_some(index)
    }

    pub(crate) fn id(&self, index: usize) -> &GlobalElementId {
        &self.records[index].id
    }

    /// The records being prepainted right now, for something deferred from
    /// them to be counted as theirs.
    pub(crate) fn open_records(&self) -> EnclosingRetained {
        EnclosingRetained(self.open.iter().copied().collect())
    }

    /// Adds what was read while something deferred from `records`, innermost
    /// last, was drawn. It is the innermost one's own reading.
    pub(crate) fn add_dependencies(
        &mut self,
        records: &[usize],
        all: &RenderDependencies,
        own: &RenderDependencies,
    ) {
        for &index in records {
            let record = &mut self.records[index];
            record.dependencies = record.dependencies.union(all);
        }
        if let Some(&innermost) = records.last() {
            let record = &mut self.records[innermost];
            record.own_dependencies = record.own_dependencies.union(own);
        }
    }

    /// Adds the hovers something deferred from `records`, innermost last, was
    /// painted by.
    pub(crate) fn add_hover_dependencies(
        &mut self,
        records: &[usize],
        hovers: &[(HitboxId, bool)],
    ) {
        if hovers.is_empty() {
            return;
        }
        let extend = |hovers_so_far: &Rc<[(HitboxId, bool)]>| -> Rc<[(HitboxId, bool)]> {
            let mut all = hovers_so_far.to_vec();
            all.extend_from_slice(hovers);
            all.into()
        };
        for &index in records {
            let record = &mut self.records[index];
            record.hover_dependencies = extend(&record.hover_dependencies);
        }
        if let Some(&innermost) = records.last() {
            let record = &mut self.records[innermost];
            record.own_hovers = extend(&record.own_hovers);
        }
    }

    pub(crate) fn push(&mut self, record: RetainedSubtree) -> usize {
        let index = self.records.len();
        // Two subtrees with one id can only both be drawn; neither can be
        // found to be drawn again.
        match self.by_id.entry(record.id.clone()) {
            std::collections::hash_map::Entry::Vacant(entry) => {
                entry.insert(index);
            }
            std::collections::hash_map::Entry::Occupied(entry) => {
                let other = *entry.get();
                self.records[other].paint = PaintStatus::Unpainted;
            }
        }
        self.records.push(record);
        index
    }

    /// Shifts the paint ranges of records copied along with a subtree drawn
    /// from last frame, now that it has been painted, and forgets those that
    /// were not.
    pub(crate) fn finish_frame(&mut self) {
        debug_assert!(self.open.is_empty());
        for index in 0..self.records.len() {
            let PaintStatus::Pending { anchor } = self.records[index].paint else {
                continue;
            };
            let shift = match &self.records[anchor].paint {
                PaintStatus::Painted {
                    source: Some(source),
                } if anchor != index => Some((
                    source.clone(),
                    self.records[anchor].paint_range.start.clone(),
                )),
                _ => None,
            };
            let record = &mut self.records[index];
            match shift {
                Some((from, to)) => {
                    record.paint_range = record.paint_range.start.shifted(&from, &to)
                        ..record.paint_range.end.shifted(&from, &to);
                    record.paint = PaintStatus::Painted { source: None };
                }
                None => record.paint = PaintStatus::Unpainted,
            }
        }
    }
}

/// Upstream's work-counter test expects ancestors to render on child updates.
/// Keep that test's upstream drawing semantics; retained behavior is tested in fast/.
#[cfg(test)]
pub(crate) fn upstream_work_counter_test(window: &mut Window) {
    window.set_view_retention(false);
}

impl Window {
    /// Sets whether a view is drawn again from what it drew on the last frame
    /// while nothing it depends on has changed, which is the default. A view
    /// depends on itself, on every entity and global read while it was
    /// rendered, laid out, prepainted and painted, on what it inherits from
    /// where it is drawn — bounds, content mask, text style, opacity — and on
    /// the hovers it was painted by. Anything else a view's render reads, it
    /// is notified of, as a cached view is.
    ///
    /// Turning it off draws every view from scratch each frame, as upstream
    /// GPUI does. The `GPUI_VIEW_RETENTION=0` environment variable turns it
    /// off for every window.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_view_retention(&mut self, enabled: bool) {
        if self.retained_state.view_retention != enabled {
            self.retained_state.view_retention = enabled;
            self.refresh();
        }
    }

    /// Whether views are drawn again from what they drew on the last frame.
    /// See [`Window::set_view_retention`].
    #[cfg(any(test, feature = "test-support"))]
    pub fn view_retention(&self) -> bool {
        self.retained_state.view_retention
    }

    /// The record `id` left last frame, if nothing about this frame rules out
    /// drawing it again: it did not read anything that changed, is not
    /// hovered differently and was not marked by an interaction.
    ///
    /// Where it is drawn is not checked here; see
    /// [`Window::retained_context_matches`].
    pub(crate) fn reusable_retained(&self, id: &GlobalElementId, cx: &App) -> Option<usize> {
        self.reusable_record(id, cx, false)
    }

    /// The record the cached view `id` left last frame, if nothing about
    /// this frame rules out drawing it again, as [`Self::reusable_retained`]
    /// finds it, but for what it read updated without being notified, which
    /// does not draw a cached view again (see
    /// [`App::notified_dependencies_changed`]).
    pub(crate) fn reusable_cached(&self, id: &GlobalElementId, cx: &App) -> Option<usize> {
        self.reusable_record(id, cx, true)
    }

    /// Whether [`crate::TextSystem::add_fonts`] bumped `font_generation` after
    /// this frame began, invalidating line layout ranges recorded earlier.
    #[inline]
    pub(crate) fn fonts_stale(&self) -> bool {
        self.retained_state
            .font_generation
            .is_some_and(|generation| generation != self.text_system.layout_index().font_generation)
    }

    fn reusable_record(&self, id: &GlobalElementId, cx: &App, cached: bool) -> Option<usize> {
        if self.refreshing
            || cx.has_active_drag()
            || crate::fast::a11y::stale(&self.a11y)
            || self.fonts_stale()
            || self.retained_state.dirty_subtrees.contains(id)
            || self.next_frame.retained.by_id.contains_key(id)
            || crate::fast::layers::paint::inside_layer(self)
        {
            return None;
        }
        let index = self.rendered_frame.retained.find(id)?;
        let record = &self.rendered_frame.retained.records[index];
        let changed = if cached {
            cx.notified_dependencies_changed(&record.dependencies)
        } else {
            cx.dependencies_changed(&record.dependencies, self.inside_notified_view())
        };
        if changed
            || crate::fast::layers::invalidate::offset_read_changed(self, &record.dependencies)
            || !self.hovers_unchanged(&record.hover_dependencies)
        {
            return None;
        }
        Some(index)
    }

    /// Whether the subtree last frame's record `previous` stands for would be
    /// drawn at `bounds` just as it was.
    pub(crate) fn retained_context_matches(&self, previous: usize, bounds: Bounds<Pixels>) -> bool {
        let context = &self.rendered_frame.retained.records[previous].context;
        !crate::fast::layers::paint::inside_layer(self)
            && !self.fonts_stale()
            && context.bounds == bounds
            && context.element_offset == self.element_offset()
            && context.opacity == self.element_opacity
            && context.content_mask == self.content_mask()
            && context.text_style == self.text_style()
            && context.rem_size == self.rem_size()
            && context.popup_band == crate::fast::beyond_window::bands::prepaint_band(self)
    }

    /// Lays out the view last frame's record `previous` stands for as it was
    /// laid out then, without building it, if it can be: its content left
    /// every node it was laid out with, and inherits what it did.
    pub(crate) fn reuse_retained_layout(
        &mut self,
        previous: usize,
        cx: &mut App,
    ) -> Option<(LayoutId, Option<StateReadSpan>)> {
        let record = &self.rendered_frame.retained.records[previous];
        let layout = record.layout.as_ref()?;
        // A record over no keys cannot keep its root.
        if layout.keys.is_empty() {
            return None;
        }
        if layout.rem_size != self.rem_size() || layout.text_style != self.text_style() {
            return None;
        }
        if !self
            .layout_engine
            .as_mut()
            .unwrap()
            .try_keep_retained(&layout.keys)
        {
            return None;
        }
        self.next_frame
            .accessed_element_states
            .extend(layout.element_states.iter().cloned());
        let root = layout.root;
        let start = cx.state_read_position();
        cx.replay_dependencies(&record.dependencies);
        Some((root, cx.state_reads_since(start)))
    }

    /// Gives back the layout nodes [`Window::reuse_retained_layout`] kept, for
    /// a view that has to be built after all.
    pub(crate) fn release_retained_layout(&mut self, previous: usize) {
        if let Some(layout) = self.rendered_frame.retained.records[previous]
            .layout
            .as_ref()
        {
            self.layout_engine
                .as_mut()
                .unwrap()
                .release_kept(&layout.keys);
        }
    }

    /// The node the view last frame's record `previous` stands for was laid
    /// out at.
    pub(crate) fn retained_layout_root(&self, previous: usize) -> Option<LayoutId> {
        self.rendered_frame.retained.records[previous]
            .layout
            .as_ref()
            .map(|layout| layout.root)
    }

    /// Starts recording a view's layout request, to lay it out again as it
    /// was without building it. See [`RetainedLayout`].
    pub(crate) fn begin_retained_layout(&mut self, cx: &mut App) -> RetainedLayoutRecording {
        RetainedLayoutRecording {
            keys: self.record_claimed_layout_keys(),
            transient: self.layout_engine.as_ref().unwrap().transient_count(),
            element_states: self.next_frame.accessed_element_states.len(),
            dependencies: cx.begin_recording_dependencies(),
            text_style: self.text_style(),
            rem_size: self.rem_size(),
            parent_layout_key: self.parent_layout_key(),
            render: None,
        }
    }

    /// Ends `recording` for a layout request that produced `root`, returning
    /// what was read during it and, if its layout can be reused, how.
    pub(crate) fn finish_retained_layout(
        &mut self,
        recording: RetainedLayoutRecording,
        root: LayoutId,
        cx: &mut App,
    ) -> (Option<Rc<RetainedLayout>>, RecordedDependencies) {
        let keys = self.finish_recording_claimed_layout_keys(recording.keys);
        let pending = cx.pending_layout_reads(&recording.dependencies);
        let mut dependencies = cx.finish_recording_dependencies(recording.dependencies);
        dependencies.pending = pending;
        dependencies.render = recording.render;
        // A node nothing retains is gone at the end of the frame.
        if self.layout_engine.as_ref().unwrap().transient_count() != recording.transient {
            return (None, dependencies);
        }
        let layout = RetainedLayout {
            root,
            keys,
            element_states: self.next_frame.accessed_element_states[recording.element_states..]
                .to_vec(),
            text_style: recording.text_style,
            rem_size: recording.rem_size,
            parent_layout_key: recording.parent_layout_key,
        };
        (Some(Rc::new(layout)), dependencies)
    }

    /// Draws the subtree last frame's record `previous` stands for again, as
    /// far as its prepaint goes, returning its record in this frame for
    /// [`Window::reuse_retained_paint`]. What it read is read again unless
    /// its layout already was reused, which did that.
    pub(crate) fn reuse_retained_prepaint(
        &mut self,
        previous: usize,
        layout_reused: bool,
        cx: &mut App,
    ) -> usize {
        let (prepaint_range, layout_keys) = {
            let record = &self.rendered_frame.retained.records[previous];
            (record.prepaint_range.clone(), record.layout_keys.clone())
        };
        self.keep_retained_layout(&layout_keys);
        self.layout_engine
            .as_mut()
            .unwrap()
            .retention
            .stats
            .views_reused += 1;
        let start = self.prepaint_index();
        self.reuse_prepaint(prepaint_range.clone());
        self.keep_splice_replay_source(&prepaint_range, &start);
        let end = self.prepaint_index();
        if !layout_reused {
            cx.replay_dependencies(&self.rendered_frame.retained.records[previous].dependencies);
        }

        // The nested records can be shifted into this frame only if the copy
        // is what it was copied from, entry for entry.
        let expected = prepaint_range.end.shifted(&prepaint_range.start, &start);
        let copied_whole = end == expected;
        #[cfg(debug_assertions)]
        {
            let generation = end.line_layout_index.font_generation;
            let fonts_changed = prepaint_range.start.line_layout_index.font_generation
                != generation
                || prepaint_range.end.line_layout_index.font_generation != generation
                || start.line_layout_index.font_generation != generation;
            debug_assert!(
                copied_whole || prepaint_mismatch_explained(&end, &expected, fonts_changed),
                "a reused prepaint range changed length"
            );
        }
        if copied_whole {
            crate::fast::layers::reuse::follow_prepaint(self, &prepaint_range, &start);
        }
        // Nothing written since the records were built changed what they
        // read, or they would not be reused: they are up to date as of now.
        let writes_now = cx.entities.write_generation();
        let source = &self.rendered_frame.retained;
        let target = &mut self.next_frame.retained;
        target.reused_any = true;
        let anchor = target.records.len();
        let nested = if copied_whole {
            source.records[previous].nested
        } else {
            0
        };
        for index in previous..=previous + nested {
            let record = &source.records[index];
            let paint = match record.paint {
                PaintStatus::Painted { .. } => PaintStatus::Pending { anchor },
                _ => PaintStatus::Unpainted,
            };
            let prepaint_range = if index == previous {
                start.clone()..end.clone()
            } else {
                record
                    .prepaint_range
                    .start
                    .shifted(&prepaint_range.start, &start)
                    ..record
                        .prepaint_range
                        .end
                        .shifted(&prepaint_range.start, &start)
            };
            target.push(RetainedSubtree {
                id: record.id.clone(),
                prepaint_range,
                paint_range: record.paint_range.clone(),
                paint,
                nested: if index == previous {
                    nested
                } else {
                    record.nested
                },
                context: record.context.clone(),
                dependencies: record.dependencies.written_up_to(writes_now),
                own_dependencies: record.own_dependencies.written_up_to(writes_now),
                render_offset_reads: record.render_offset_reads.clone(),
                render_dependencies: record
                    .render_dependencies
                    .as_ref()
                    .map(|render| render.written_up_to(writes_now)),
                hover_dependencies: record.hover_dependencies.clone(),
                own_hovers: record.own_hovers.clone(),
                layout_keys: record.layout_keys.clone(),
                layout: record.layout.clone(),
                rebuild: record.rebuild.clone(),
            });
        }
        anchor
    }

    /// Draws the subtree whose prepaint [`Window::reuse_retained_prepaint`]
    /// drew again as far as its paint goes.
    pub(crate) fn reuse_retained_paint(&mut self, index: usize) {
        let record = &self.next_frame.retained.records[index];
        let PaintStatus::Pending { .. } = record.paint else {
            return;
        };
        let source = record.paint_range.clone();
        let hovers = record.hover_dependencies.clone();
        let id = record.id.clone();
        let opacity_changed = record.context.opacity.to_bits() != self.element_opacity.to_bits();
        let offset_changed =
            crate::fast::layers::invalidate::offset_read_changed(self, &record.dependencies);

        let start = self.paint_index();
        self.reuse_paint(source.clone());
        let end = self.paint_index();
        let expected = source.end.shifted(&source.start, &start);
        let copied_whole = end == expected;
        #[cfg(debug_assertions)]
        {
            let generation = end.line_layout_index.font_generation;
            let fonts_changed = source.start.line_layout_index.font_generation != generation
                || source.end.line_layout_index.font_generation != generation
                || start.line_layout_index.font_generation != generation;
            debug_assert!(
                copied_whole || paint_mismatch_explained(&end, &expected, fonts_changed),
                "a reused paint range changed length"
            );
        }
        if copied_whole {
            crate::fast::layers::reuse::follow_paint(self, &source, &start);
        }
        let record = &mut self.next_frame.retained.records[index];
        record.paint_range = start..end;
        record.paint = PaintStatus::Painted {
            source: copied_whole.then_some(source.start),
        };

        // The hovers were checked against last frame's hitboxes; this
        // frame's could put something over the subtree. That is found out
        // only now, too late to build it again, so it is built on the next
        // frame, which is asked for. An ancestor's hover style can also
        // change opacity after prepaint, and another view can change an
        // offset after the reuse check.
        if opacity_changed || offset_changed || !self.hovers_unchanged(&hovers) {
            self.retained_state
                .subtrees_dirty_next_frame
                .extend(self.retained_state.subtree_stack.iter().cloned());
            self.retained_state.subtrees_dirty_next_frame.insert(id);
            self.request_animation_frame();
        }
        // Subtrees around this one depend on these hovers too.
        self.add_nested_hovers(&hovers);
    }

    /// Adds the hovers a subtree nested in the one being painted was painted
    /// by, as the enclosing subtrees' hovers but not as their own.
    pub(crate) fn add_nested_hovers(&mut self, hovers: &[(HitboxId, bool)]) {
        if self.retained_state.subtree_stack.is_empty() {
            return;
        }
        self.take_hover_reads();
        let state = &mut self.retained_state;
        let start = state.hover_dependencies.len();
        state.hover_dependencies.extend_from_slice(hovers);
        if let Some(open) = state.open_paints.last_mut() {
            open.nested.push(start..state.hover_dependencies.len());
        }
    }

    /// Starts recording the prepaint of the retained subtree `id`, which is
    /// being built. Interactions inside it mark it to be built again, and
    /// whatever it lays out, reads and inherits is recorded.
    pub(crate) fn begin_retained(
        &mut self,
        id: &GlobalElementId,
        cx: &mut App,
    ) -> RetainedRecording {
        self.layout_engine
            .as_mut()
            .unwrap()
            .retention
            .stats
            .views_built += 1;
        let start = self.prepaint_index();
        let inside_layer = crate::fast::layers::paint::inside_layer(self);
        let retained = &mut self.next_frame.retained;
        let index = (!retained.by_id.contains_key(id) && !inside_layer).then(|| {
            let index = retained.push(RetainedSubtree {
                id: id.clone(),
                prepaint_range: start.clone()..start,
                paint_range: PaintIndex::default()..PaintIndex::default(),
                paint: PaintStatus::Unpainted,
                nested: 0,
                context: Rc::new(RetainedContext {
                    popup_band: 0,
                    bounds: Bounds::default(),
                    element_offset: crate::Point::default(),
                    content_mask: ContentMask::default(),
                    text_style: TextStyle::default(),
                    rem_size: Pixels::default(),
                    opacity: 1.,
                }),
                dependencies: RenderDependencies::default(),
                own_dependencies: RenderDependencies::default(),
                render_offset_reads: None,
                render_dependencies: None,
                hover_dependencies: Rc::new([]),
                own_hovers: Rc::new([]),
                layout_keys: Rc::new([]),
                layout: None,
                rebuild: None,
            });
            retained.open.push(index);
            index
        });
        self.retained_state.subtree_stack.push(id.clone());
        RetainedRecording {
            index,
            dependencies: cx.begin_recording_dependencies(),
            layout_keys: self.record_claimed_layout_keys(),
        }
    }

    /// Ends `recording` for a subtree prepainted at `bounds`, returning its
    /// record, if it has one, for [`Window::begin_retained_paint`].
    /// `layout` and `layout_dependencies` come from its layout request, when
    /// it was laid out by its content. `rebuild` is how the view can be built
    /// again on its own, if it can.
    pub(crate) fn finish_retained_prepaint(
        &mut self,
        recording: RetainedRecording,
        bounds: Bounds<Pixels>,
        layout: Option<Rc<RetainedLayout>>,
        mut layout_dependencies: Option<RecordedDependencies>,
        rebuild: Option<Rebuild>,
        cx: &mut App,
    ) -> Option<usize> {
        let layout_keys = self.finish_recording_claimed_layout_keys(recording.layout_keys);
        let mut dependencies = cx.finish_recording_dependencies(recording.dependencies);
        if let Some(layout) = &mut layout_dependencies {
            layout.finish_layout_reads(cx);
        }
        let id = self.retained_state.subtree_stack.pop();
        let Some(index) = recording.index else {
            // Inside a layer's content: the layer keeps how it was laid out.
            if let (Some(id), Some(layout), Some(layout_dependencies)) =
                (id, layout, layout_dependencies)
                && crate::fast::layers::paint::inside_layer(self)
            {
                crate::fast::layers::reuse::keep_view_layout(
                    self,
                    id,
                    layout,
                    layout_dependencies.all.union(&dependencies.all),
                );
            }
            return None;
        };
        let render_offset_reads = layout_dependencies
            .as_ref()
            .map(|layout| layout.own.offset_reads.clone());
        if let Some(layout_dependencies) = layout_dependencies {
            dependencies = RecordedDependencies {
                pending: None,
                all: layout_dependencies.all.union(&dependencies.all),
                own: layout_dependencies.own.union(&dependencies.own),
                render: layout_dependencies.render,
            };
        }
        let context = RetainedContext {
            popup_band: crate::fast::beyond_window::bands::prepaint_band(self),
            bounds,
            element_offset: self.element_offset(),
            content_mask: self.content_mask(),
            text_style: self.text_style(),
            rem_size: self.rem_size(),
            opacity: self.element_opacity,
        };
        let end = self.prepaint_index();
        let retained = &mut self.next_frame.retained;
        debug_assert_eq!(retained.open.last(), Some(&index));
        retained.open.pop();
        let nested = retained.records.len() - index - 1;
        let record = &mut retained.records[index];
        record.prepaint_range.end = end;
        record.nested = nested;
        record.context = Rc::new(context);
        record.dependencies = dependencies.all;
        record.own_dependencies = dependencies.own;
        record.render_offset_reads = render_offset_reads;
        record.render_dependencies = dependencies.render;
        record.layout_keys = layout_keys.into();
        record.layout = layout;
        record.rebuild = rebuild.map(Rc::new);
        Some(index)
    }

    /// Starts recording the paint of the retained subtree `id`, whose
    /// prepaint left the record `index`.
    pub(crate) fn begin_retained_paint(
        &mut self,
        index: Option<usize>,
        id: &GlobalElementId,
        cx: &mut App,
    ) -> RetainedPaintRecording {
        self.retained_state.subtree_stack.push(id.clone());
        self.take_hover_reads();
        self.retained_state
            .open_paints
            .push(OpenPaint { nested: Vec::new() });
        RetainedPaintRecording {
            index,
            start: self.paint_index(),
            hovers_start: self.retained_state.hover_dependencies.len(),
            dependencies: cx.begin_recording_dependencies(),
        }
    }

    /// Ends `recording`, keeping what the subtree painted, the hovers it was
    /// painted by and what it read.
    pub(crate) fn finish_retained_paint(
        &mut self,
        recording: RetainedPaintRecording,
        cx: &mut App,
    ) {
        self.take_hover_reads();
        self.retained_state.subtree_stack.pop();
        let dependencies = cx.finish_recording_dependencies(recording.dependencies);
        let nested = self
            .retained_state
            .open_paints
            .pop()
            .map(|open| open.nested)
            .unwrap_or_default();
        let state = &mut self.retained_state;
        let hovers_end = state.hover_dependencies.len();
        // The hovers this subtree added are nested in the one around it.
        if let Some(open) = state.open_paints.last_mut() {
            open.nested.push(recording.hovers_start..hovers_end);
        }
        let Some(index) = recording.index else {
            return;
        };
        let end = self.paint_index();
        let all = &self.retained_state.hover_dependencies[recording.hovers_start..hovers_end];
        let mut own = Vec::new();
        let mut cursor = recording.hovers_start;
        for range in &nested {
            if range.start > cursor {
                own.extend_from_slice(&self.retained_state.hover_dependencies[cursor..range.start]);
            }
            cursor = cursor.max(range.end);
        }
        if hovers_end > cursor {
            own.extend_from_slice(&self.retained_state.hover_dependencies[cursor..hovers_end]);
        }
        let hovers: Rc<[(HitboxId, bool)]> = all.into();
        let record = &mut self.next_frame.retained.records[index];
        record.paint_range = recording.start..end;
        record.paint = PaintStatus::Painted { source: None };
        // Prepaint can only predict the opacity paint applies (an ancestor's
        // hover style depends on this frame's hit test): keep what was painted,
        // so a reuse under another opacity is noticed by `reuse_retained_paint`.
        let opacity = self.element_opacity;
        let record = &mut self.next_frame.retained.records[index];
        if record.context.opacity.to_bits() != opacity.to_bits() {
            Rc::make_mut(&mut record.context).opacity = opacity;
        }
        record.hover_dependencies = hovers;
        record.own_hovers = own.into();
        record.dependencies = record.dependencies.union(&dependencies.all);
        record.own_dependencies = record.own_dependencies.union(&dependencies.own);
    }

    /// Takes the hovers read since the last call into `hover_dependencies`,
    /// in the order they were read, before anything measures it.
    pub(crate) fn take_hover_reads(&mut self) {
        let state = &mut self.retained_state;
        let reads = state.hover_reads.get_mut();
        if !reads.is_empty() {
            state.hover_dependencies.append(reads);
        }
    }

    /// See [`crate::taffy::TaffyLayoutEngine::record_claimed_keys`].
    pub(crate) fn record_claimed_layout_keys(&mut self) -> usize {
        self.layout_engine.as_mut().unwrap().record_claimed_keys()
    }

    /// See [`crate::taffy::TaffyLayoutEngine::finish_recording_claimed_keys`].
    pub(crate) fn finish_recording_claimed_layout_keys(&mut self, start: usize) -> Vec<u64> {
        self.layout_engine
            .as_mut()
            .unwrap()
            .finish_recording_claimed_keys(start)
    }

    /// See [`crate::taffy::TaffyLayoutEngine::keep_retained`].
    pub(crate) fn keep_retained_layout(&mut self, keys: &[u64]) {
        self.layout_engine.as_mut().unwrap().keep_retained(keys);
    }

    /// Whether every hover in `dependencies`, recorded while a reusable
    /// subtree was painted, is still as it was.
    pub(crate) fn hovers_unchanged(&self, dependencies: &[(HitboxId, bool)]) -> bool {
        dependencies
            .iter()
            .all(|(hitbox, hovered)| hitbox.hovered_now(self) == *hovered)
    }

    /// Marks dirty, as if notified, every view that last frame read something
    /// itself, outside the views nested in it, that has changed since: an
    /// entity changed (see [`App::dependencies_changed`]), a global written,
    /// a scroll or list state moved. Such a view is built again anyway; marking it dirty
    /// lets the views around it be drawn from last frame around it (see
    /// [`crate::fast::splice`]) instead of being built again because
    /// something nested in them changed.
    pub(crate) fn mark_changed_retained_views_dirty(&mut self, cx: &App) {
        if !self.retained_state.view_retention || self.refreshing {
            return;
        }
        let notified = &self.retained_state.notified_entities;
        let records = &self.rendered_frame.retained.records;
        let mut changed = SmallVec::<[EntityId; 8]>::new();
        // The last record inside each cached view the walk is in, innermost
        // last.
        let mut cached = SmallVec::<[usize; 4]>::new();
        for (index, record) in records.iter().enumerate() {
            while cached.last().is_some_and(|until| index > *until) {
                cached.pop();
            }
            let Some(entity) = crate::fast::splice::view_entity(&record.id) else {
                continue;
            };
            let changed_alone = || {
                crate::fast::layers::invalidate::offset_read_changed(self, &record.own_dependencies)
            };
            if record.is_cached() {
                // A cached view is drawn again for what is notified, not
                // for what is only updated. See
                // `App::notified_dependencies_changed`.
                if cx.notified_dependencies_changed(&record.own_dependencies) || changed_alone() {
                    changed.push(entity);
                }
                cached.push(index + record.nested);
                continue;
            }
            let inside_notified = !notified.is_empty()
                && self
                    .rendered_frame
                    .dispatch_tree
                    .view_path_reversed(entity)
                    .any(|view| notified.contains(&view));
            if !cx.dependencies_changed(&record.own_dependencies, inside_notified)
                && !changed_alone()
            {
                continue;
            }
            // A view inside a cached view only updated is built again only
            // if the cached view is, as upstream does.
            if !cached.is_empty() && !cx.notified_dependencies_changed(&record.own_dependencies) {
                continue;
            }
            changed.push(entity);
        }
        // As a notification marks a view and the views around it.
        for entity in changed {
            for view in self.rendered_frame.dispatch_tree.view_path_reversed(entity) {
                if !self.dirty_views.insert(view) {
                    break;
                }
            }
        }
    }

    /// Whether the view being drawn, or one around it, was notified since
    /// the last frame. See [`App::dependencies_changed`].
    pub(crate) fn inside_notified_view(&self) -> bool {
        let notified = &self.retained_state.notified_entities;
        !notified.is_empty()
            && self
                .rendered_entity_stack
                .iter()
                .any(|entity| notified.contains(entity))
    }
}

/// Where a frame's paint stands in what gpui-fast adds to the frame: the
/// part of a [`PaintIndex`] upstream's lacks.
#[derive(Clone, Default, PartialEq)]
pub(crate) struct FastPaintIndex {
    pub(crate) window_control_hitboxes: usize,
    pub(crate) a11y_actions: usize,
}

impl FastPaintIndex {
    #[inline(always)]
    pub(crate) fn new(window: &Window) -> Self {
        FastPaintIndex {
            window_control_hitboxes: window.next_frame.window_control_hitboxes.len(),
            a11y_actions: crate::fast::a11y::actions_index(window),
        }
    }
}

/// Copies what last frame's paint of `range` added that upstream's
/// [`Window::reuse_paint`] leaves out: a subtree drawn again from last frame
/// would otherwise lose the window controls it painted and the listeners
/// for accessibility actions it registered.
#[inline(always)]
pub(crate) fn reuse_paint_records(window: &mut Window, range: &Range<PaintIndex>) {
    window.next_frame.window_control_hitboxes.extend(
        window.rendered_frame.window_control_hitboxes
            [range.start.fast.window_control_hitboxes..range.end.fast.window_control_hitboxes]
            .iter()
            .cloned(),
    );
    crate::fast::a11y::reuse_paint(window, range);
}

/// The retained subtrees around the element being painted, for a listener
/// to mark if what it listens for changes the element's look.
#[inline(always)]
pub(crate) fn enclosing_retained_subtrees(window: &Window) -> SmallVec<[GlobalElementId; 2]> {
    window
        .retained_state
        .subtree_stack
        .iter()
        .cloned()
        .collect()
}

/// Notes that what is being painted inside a retained subtree looks the
/// way it does because `hitbox` is, or is not, hovered: anything painted
/// that asked whether it is, a hover style or an element of its own.
///
/// Returns the answer when it is noted, having worked it out to note it,
/// and `None` when nothing is being drawn to note it for.
#[inline(always)]
pub(crate) fn note_hover_read(window: &Window, hitbox: HitboxId) -> Option<bool> {
    if window.retained_state.subtree_stack.is_empty() {
        return None;
    }
    let hovered = hitbox.hovered_now(window);
    window
        .retained_state
        .hover_reads
        .borrow_mut()
        .push((hitbox, hovered));
    Some(hovered)
}

/// Marks the innermost of the retained subtrees an interaction happened
/// in to be built again rather than reused on the next frame. Its
/// listener notifies the view it is in, which marks the views around it
/// dirty, so they are drawn from last frame around it where they can be
/// rather than built again.
#[inline(always)]
pub(crate) fn invalidate_retained_subtrees(window: &mut Window, subtrees: &[GlobalElementId]) {
    window
        .retained_state
        .dirty_subtrees
        .extend(subtrees.last().cloned());
}

/// Starts prepainting the deferred draw at `deferred_draw_ix` as a part of
/// the retained subtrees it was deferred from, though it is drawn after
/// them: what it listens for marks them, and what it reads is theirs.
#[inline]
pub(crate) fn begin_deferred_prepaint(
    window: &mut Window,
    deferred_draw_ix: usize,
    cx: &mut App,
) -> Option<DeferredRetainedRecording> {
    crate::fast::beyond_window::begin_prepaint(window, deferred_draw_ix);
    let enclosing = &window.next_frame.deferred_draws[deferred_draw_ix].enclosing_retained;
    if enclosing.0.is_empty() {
        return None;
    }
    let enclosing = enclosing.clone();
    window.retained_state.subtree_stack.extend(
        enclosing
            .0
            .iter()
            .map(|&index| window.next_frame.retained.id(index).clone()),
    );
    Some(DeferredRetainedRecording {
        enclosing,
        dependencies: cx.begin_recording_dependencies(),
        hovers_start: None,
    })
}

/// Starts painting a deferred draw as a part of the retained subtrees it
/// was deferred from, though it is painted after them: an interaction in
/// it marks them, and what it reads and is hovered by is theirs.
#[inline]
pub(crate) fn begin_deferred_paint(
    window: &mut Window,
    enclosing: &EnclosingRetained,
    cx: &mut App,
) -> Option<DeferredRetainedRecording> {
    if enclosing.0.is_empty() {
        return None;
    }
    window.retained_state.subtree_stack.extend(
        enclosing
            .0
            .iter()
            .map(|&index| window.next_frame.retained.id(index).clone()),
    );
    window.take_hover_reads();
    Some(DeferredRetainedRecording {
        enclosing: enclosing.clone(),
        dependencies: cx.begin_recording_dependencies(),
        hovers_start: Some(window.retained_state.hover_dependencies.len()),
    })
}

/// The retained records a deferred draw's prepaint left in the frame it was
/// drawn in, copied along with it when it is drawn from that frame.
///
/// The views a deferred draw holds are prepainted after the subtrees it was
/// deferred from, so their records are not nested in any of them and are not
/// copied along when one is drawn from last frame. Without copying them with
/// the deferred draw they would be missing from the frame that drew it from
/// last frame, and a cached view in it would be built again on the next frame
/// that builds the deferred draw, though nothing it reads changed.
#[derive(Clone, Default)]
pub(crate) struct DeferredRecords(Range<usize>);

/// The prepaint of one deferred draw, for the records it leaves to be noted
/// as its own. See [`DeferredRecords`].
pub(crate) struct DeferredRecording {
    records_start: usize,
    prepaint_start: PrepaintStateIndex,
}

impl DeferredRecording {
    /// Starts recording the deferred draw about to be prepainted.
    #[inline(always)]
    pub(crate) fn start(window: &Window) -> Self {
        Self {
            records_start: window.next_frame.retained.records.len(),
            prepaint_start: window.prepaint_index(),
        }
    }
}

/// Ends `recording` of the deferred draw at `deferred_draw_ix`, right after
/// it was prepainted. When it was drawn from last frame rather than built,
/// the records it left there are copied along with it first.
#[inline(always)]
pub(crate) fn end_deferred_records(
    recording: DeferredRecording,
    window: &mut Window,
    deferred_draw_ix: usize,
    cx: &App,
) {
    if window.next_frame.deferred_draws[deferred_draw_ix]
        .element
        .is_none()
    {
        reuse_deferred_prepaint(window, deferred_draw_ix, &recording.prepaint_start, cx);
    }
    let end = window.next_frame.retained.records.len();
    window.next_frame.deferred_draws[deferred_draw_ix].retained_records =
        DeferredRecords(recording.records_start..end);
}

/// Copies the records last frame's deferred draw at `deferred_draw_ix` left
/// into this frame, now that its prepaint was drawn again from last frame
/// starting at `start`.
fn reuse_deferred_prepaint(
    window: &mut Window,
    deferred_draw_ix: usize,
    start: &PrepaintStateIndex,
    cx: &App,
) {
    let deferred_draw = &window.next_frame.deferred_draws[deferred_draw_ix];
    let records = deferred_draw.retained_records.0.clone();
    if records.is_empty() {
        return;
    }
    // Still last frame's: it is set once the draw is prepainted.
    let source = deferred_draw.prepaint_range.clone();
    // The records can be shifted into this frame only if the copy is what
    // it was copied from, entry for entry.
    if window.prepaint_index() != source.end.shifted(&source.start, start) {
        return;
    }
    for index in records.clone() {
        let layout_keys = window.rendered_frame.retained.records[index]
            .layout_keys
            .clone();
        window.keep_retained_layout(&layout_keys);
    }
    // Nothing written since the records were built changed what they read,
    // or the deferred draw would not be drawn again from them.
    let writes_now = cx.entities.write_generation();
    let source_records = &window.rendered_frame.retained;
    let target = &mut window.next_frame.retained;
    target.reused_any = true;
    for index in records {
        let record = &source_records.records[index];
        // Its own anchor: painted by `reuse_deferred_paint`, or forgotten
        // when the frame finishes.
        let paint = match record.paint {
            PaintStatus::Painted { .. } => PaintStatus::Pending {
                anchor: target.records.len(),
            },
            _ => PaintStatus::Unpainted,
        };
        target.push(RetainedSubtree {
            id: record.id.clone(),
            prepaint_range: record.prepaint_range.start.shifted(&source.start, start)
                ..record.prepaint_range.end.shifted(&source.start, start),
            paint_range: record.paint_range.clone(),
            paint,
            nested: record.nested,
            context: record.context.clone(),
            dependencies: record.dependencies.written_up_to(writes_now),
            own_dependencies: record.own_dependencies.written_up_to(writes_now),
            render_offset_reads: record.render_offset_reads.clone(),
            render_dependencies: record
                .render_dependencies
                .as_ref()
                .map(|render| render.written_up_to(writes_now)),
            hover_dependencies: record.hover_dependencies.clone(),
            own_hovers: record.own_hovers.clone(),
            layout_keys: record.layout_keys.clone(),
            layout: record.layout.clone(),
            rebuild: record.rebuild.clone(),
        });
    }
}

/// Shifts the paint of the records [`reuse_deferred_prepaint`] copied for
/// `deferred_draw`, now that its paint, still last frame's, was drawn again
/// from last frame starting at `start`.
pub(crate) fn reuse_deferred_paint(
    window: &mut Window,
    deferred_draw: &crate::window::DeferredDraw,
    start: &PaintIndex,
) {
    let records = deferred_draw.retained_records.0.clone();
    if records.is_empty() {
        return;
    }
    let source = &deferred_draw.paint_range;
    let copied_whole = window.paint_index() == source.end.shifted(&source.start, start);
    for record in &mut window.next_frame.retained.records[records] {
        if let PaintStatus::Pending { .. } = record.paint {
            if copied_whole {
                record.paint_range = record.paint_range.start.shifted(&source.start, start)
                    ..record.paint_range.end.shifted(&source.start, start);
                record.paint = PaintStatus::Painted { source: None };
            } else {
                record.paint = PaintStatus::Unpainted;
            }
        }
    }
}

/// Ends `recording`, adding what the deferred draw read, and the hovers it
/// was painted by, to the retained subtrees it was deferred from.
#[inline]
pub(crate) fn finish_deferred(
    window: &mut Window,
    recording: Option<DeferredRetainedRecording>,
    cx: &mut App,
) {
    crate::fast::beyond_window::finish_deferred(window);
    let Some(recording) = recording else {
        return;
    };
    window.take_hover_reads();
    let dependencies = cx.finish_recording_dependencies(recording.dependencies);
    window.retained_state.subtree_stack.clear();
    let enclosing = &recording.enclosing.0;
    window
        .next_frame
        .retained
        .add_dependencies(enclosing, &dependencies.all, &dependencies.own);
    if let Some(hovers_start) = recording.hovers_start {
        let hovers = window
            .retained_state
            .hover_dependencies
            .split_off(hovers_start);
        window
            .next_frame
            .retained
            .add_hover_dependencies(enclosing, &hovers);
    }
}

/// Ends the retained bookkeeping of the frame being drawn, before it
/// becomes the rendered frame.
#[inline]
pub(crate) fn finish_retained_frame(window: &mut Window) {
    // The sprite atlas may be cleared when the frame is presented.
    window.fast_glyph_bounds.finish_frame();
    window.retained_state.prebuilt.clear();
    window.retained_state.dirty_subtrees =
        mem::take(&mut window.retained_state.subtrees_dirty_next_frame);
    window.retained_state.hover_dependencies.clear();
    window.retained_state.hover_reads.get_mut().clear();
    window.retained_state.rendering_since.clear();
    window.retained_state.render_writes.clear();
    window.next_frame.retained.finish_frame();
    crate::fast::layers::paint::finish_frame(window);
    crate::fast::layers::finish_frame(window);
    crate::fast::dynamic_textures::finish_frame(window);
    if window.fonts_stale() {
        window.fast_layers.layers.clear();
        window.on_next_frame(|window, _| window.refresh());
    }
}

#[cfg(debug_assertions)]
fn prepaint_mismatch_explained(
    actual: &PrepaintStateIndex,
    expected: &PrepaintStateIndex,
    fonts_changed: bool,
) -> bool {
    if !fonts_changed {
        return false;
    }
    let mut normalized = actual.clone();
    normalized.line_layout_index = expected.line_layout_index.clone();
    normalized == *expected
}

#[cfg(debug_assertions)]
fn paint_mismatch_explained(
    actual: &PaintIndex,
    expected: &PaintIndex,
    fonts_changed: bool,
) -> bool {
    if !fonts_changed {
        return false;
    }
    let mut normalized = actual.clone();
    normalized.line_layout_index = expected.line_layout_index.clone();
    normalized == *expected
}

// These reach into the window's layout state, for views drawn again at the
// layout they kept.
impl Window {
    /// How many writes that change a layout the engine has made. See
    /// [`crate::taffy::TaffyLayoutEngine::layout_changes`].
    pub(crate) fn layout_changes(&self) -> u64 {
        self.layout_engine.as_ref().unwrap().layout_changes()
    }

    /// How many measurements the engine has been given to take again. See
    /// [`crate::taffy::TaffyLayoutEngine::remeasures`].
    pub(crate) fn layout_remeasures(&self) -> u64 {
        self.layout_engine.as_ref().unwrap().remeasures()
    }

    /// Takes the measurements given to the nodes under `layout_id` again,
    /// against what they measured before, and whether one came out otherwise:
    /// only then does the subtree have to be laid out again.
    pub(crate) fn remeasure_changes_layout(&mut self, layout_id: LayoutId, cx: &mut App) -> bool {
        let mut layout_engine = self.layout_engine.take().unwrap();
        crate::fast::layout::replay_pending_measures(&mut layout_engine, self, cx);
        let dirty = layout_engine.taffy.dirty(layout_id.into()).unwrap_or(true);
        self.layout_engine = Some(layout_engine);
        dirty
    }

    /// See [`crate::taffy::TaffyLayoutEngine::relayout_in_place`].
    pub(crate) fn relayout_in_place(
        &mut self,
        layout_id: LayoutId,
        available_space: Size<AvailableSpace>,
        cx: &mut App,
    ) {
        let mut layout_engine = self.layout_engine.take().unwrap();
        layout_engine.relayout_in_place(layout_id, available_space, self, cx);
        self.layout_engine = Some(layout_engine);
    }
}

impl HitboxId {
    /// Whether the hitbox is hovered, as [`HitboxId::is_hovered`] answers,
    /// without noting that it was asked.
    pub(crate) fn hovered_now(self, window: &Window) -> bool {
        if window.captured_hitbox == Some(self) {
            return true;
        }
        if crate::fast::layers::hover_freeze::hides_hover(window) {
            return false;
        }
        self.hit_test(window)
    }
}
