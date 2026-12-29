// Modified by Longbridge for gpui-fast.
// Modified for creso-kit; see kit/ORIGIN.md.
//! Drawing a view as a retained subtree. See [`crate::fast::retained`].

use super::*;
use crate::StyleRefinement;
use crate::fast::splice::RebuildHandle;

// These two are the associated types of `impl Element for ViewElement<V>`, so
// Rust requires them to be `pub`; this module is private and they are not
// exported, so nothing outside the crate can name them.

/// How a view was laid out, for its prepaint to follow up on.
#[doc(hidden)]
pub struct ViewLayoutState(ViewLayout);

/// What a view's prepaint left for its paint.
#[doc(hidden)]
pub struct ViewPrepaintState(ViewPrepaint);

enum ViewLayout {
    /// Laid out by the style it is cached with; built at prepaint if at all.
    /// Its node is kept as a view's layout is, for it to be built again on
    /// its own inside a view drawn around it from last frame.
    Cached {
        retained: (Option<Rc<RetainedLayout>>, RecordedDependencies),
    },
    /// Built, and laid out by its content.
    Built {
        element: AnyElement,
        /// How to lay it out again without building it, and what it read
        /// while it was built and laid out, when it is retained.
        retained: Option<(Option<Rc<RetainedLayout>>, RecordedDependencies)>,
    },
    /// Laid out as it was last frame without being built, from the record
    /// it left then, which it is drawn again from if nothing moved it.
    Retained {
        previous: usize,
        reads: Option<StateReadSpan>,
    },
    /// Laid out as it was last frame around the nested views that changed,
    /// which were built again. See [`crate::fast::splice`].
    Spliced(Splice),
    /// Built and laid out already, for a view around it that was to be drawn
    /// from last frame and could not be.
    Prebuilt(Box<Prebuilt>),
    /// Laid out as the layer it is drawn in kept it, without being built,
    /// for a frame expected to composite the layer. See
    /// [`crate::fast::layers::reuse::KeptLayout`].
    Kept(Rc<RetainedLayout>),
    /// Moved on to prepaint.
    Taken,
}

pub(crate) enum ViewPrepaint {
    /// Built this frame, into its record in this frame if it has one.
    Built {
        element: AnyElement,
        record: Option<usize>,
    },
    /// Drawn from last frame, as the record at this index in this frame.
    Reused(usize),
    /// Drawn from last frame around the nested views built again.
    Spliced(SplicedPrepaint),
    /// Built for a view around it, which could not be drawn from last frame.
    Prebuilt(Box<(Prebuilt, ViewPrepaintState)>),
}

/// What drawing a view needs from the view itself.
///
/// The code below is long, and there are more than a hundred types of views. It reaches the view
/// only through this trait, so that it is compiled once and not for every type.
trait ViewSource {
    /// See [`View::has_props`].
    fn has_props(&self) -> bool;

    /// Renders the view, which happens at most once.
    fn render(&mut self, window: &mut Window, cx: &mut App) -> AnyElement;
}

impl<V: View> ViewSource for Option<V> {
    fn has_props(&self) -> bool {
        self.as_ref().is_some_and(View::has_props)
    }

    fn render(&mut self, window: &mut Window, cx: &mut App) -> AnyElement {
        crate::view::render_view(self.take().unwrap(), window, cx)
    }
}

/// A [`ViewElement`] without the type of its view.
struct ErasedView<'a> {
    source: &'a mut dyn ViewSource,
    entity_id: Option<EntityId>,
    cached_style: Option<&'a StyleRefinement>,
    rebuild: &'a RebuildHandle,
    type_name: &'static str,
}

impl<V: View> ViewElement<V> {
    #[inline]
    fn erased(&mut self) -> ErasedView<'_> {
        ErasedView {
            source: &mut self.view,
            entity_id: self.entity_id,
            cached_style: self.cached_style.as_ref(),
            rebuild: &self.rebuild,
            type_name: std::any::type_name::<V>(),
        }
    }
}

impl ErasedView<'_> {
    #[inline(never)]
    fn request_layout(
        &mut self,
        global_id: Option<&GlobalElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ViewLayout) {
        if let Some(entity_id) = self.entity_id {
            // What a parent handed the view may have changed.
            let has_props = self.source.has_props();
            // Stateful path: create a reactive boundary.
            window.with_rendered_view(entity_id, |window| match self.cached_style {
                Some(style) => {
                    let mut root_style = Style::default();
                    root_style.refine(style);
                    let recording = window.begin_retained_layout(cx);
                    let layout_id = window.request_layout(root_style, None, cx);
                    let retained = window.finish_retained_layout(recording, layout_id, cx);
                    (layout_id, ViewLayout::Cached { retained })
                }
                _ if window.retained_state.view_retention => {
                    let global_id = global_id.expect("a view always has an id");
                    if let Some((prebuilt, layout_id)) = window.take_prebuilt(global_id, cx) {
                        return (layout_id, ViewLayout::Prebuilt(Box::new(prebuilt)));
                    }
                    if !has_props
                        && !window.dirty_views.contains(&entity_id)
                        && let Some(previous) = window.reusable_retained(global_id, cx)
                        && let Some((layout_id, reads)) = window.reuse_retained_layout(previous, cx)
                    {
                        return (layout_id, ViewLayout::Retained { previous, reads });
                    }
                    if !has_props
                        && !window.dirty_views.contains(&entity_id)
                        && let Some((layout_id, kept)) =
                            crate::fast::layers::reuse::reuse_kept_layout(
                                window, global_id, entity_id, cx,
                            )
                    {
                        return (layout_id, ViewLayout::Kept(kept));
                    }
                    if !has_props
                        && window.dirty_views.contains(&entity_id)
                        && let Some(splice) = window.splice_layout(global_id, cx)
                        && let Some(root) = window.retained_layout_root(splice.previous())
                    {
                        return (root, ViewLayout::Spliced(splice));
                    }
                    let start = note_rendering(window, cx, entity_id);
                    let mut recording = window.begin_retained_layout(cx);
                    let mut element = self.source.render(window, cx);
                    note_rendered(window, cx, entity_id, start);
                    recording.rendered(cx);
                    let layout_id = element.request_layout(window, cx);
                    let retained = window.finish_retained_layout(recording, layout_id, cx);
                    (
                        layout_id,
                        ViewLayout::Built {
                            element,
                            retained: Some(retained),
                        },
                    )
                }
                _ => {
                    let mut element = self.source.render(window, cx);
                    let layout_id = element.request_layout(window, cx);
                    (
                        layout_id,
                        ViewLayout::Built {
                            element,
                            retained: None,
                        },
                    )
                }
            })
        } else {
            // Stateless path: isolate subtree via type name (no entity identity).
            window.with_id(
                ElementId::Name(crate::SharedString::new_static(self.type_name)),
                |window| {
                    let mut element = self.source.render(window, cx);
                    let layout_id = element.request_layout(window, cx);
                    (
                        layout_id,
                        ViewLayout::Built {
                            element,
                            retained: None,
                        },
                    )
                },
            )
        }
    }

    #[inline(never)]
    fn prepaint(
        &mut self,
        global_id: Option<&GlobalElementId>,
        bounds: Bounds<Pixels>,
        layout: ViewLayout,
        window: &mut Window,
        cx: &mut App,
    ) -> ViewPrepaint {
        let Some(entity_id) = self.entity_id else {
            // Stateless path: just prepaint the element.
            let ViewLayout::Built { mut element, .. } = layout else {
                unreachable!("a stateless view is always built");
            };
            window.with_id(
                ElementId::Name(crate::SharedString::new_static(self.type_name)),
                |window| {
                    element.prepaint(window, cx);
                },
            );
            return ViewPrepaint::Built {
                element,
                record: None,
            };
        };

        window.set_view_id(entity_id);
        window.with_rendered_view(entity_id, |window| {
            let global_id = global_id.expect("a view always has an id");
            match layout {
                ViewLayout::Built {
                    mut element,
                    retained: None,
                } => {
                    element.prepaint(window, cx);
                    ViewPrepaint::Built {
                        element,
                        record: None,
                    }
                }
                ViewLayout::Built {
                    mut element,
                    retained: Some((layout, mut dependencies)),
                } => {
                    let rebuild = window.rebuild_here(
                        self.rebuild,
                        None,
                        layout.as_ref().and_then(|layout| layout.parent_layout_key),
                    );
                    dependencies.before_prepaint(cx);
                    let recording = window.begin_retained(global_id, cx);
                    element.prepaint(window, cx);
                    let record = window.finish_retained_prepaint(
                        recording,
                        bounds,
                        layout,
                        Some(dependencies),
                        rebuild,
                        cx,
                    );
                    ViewPrepaint::Built { element, record }
                }
                ViewLayout::Retained { previous, reads } => {
                    if window.retained_context_matches(previous, bounds) {
                        return ViewPrepaint::Reused(
                            window.reuse_retained_prepaint(previous, true, cx),
                        );
                    }
                    cx.discard_state_reads(reads);
                    self.build_at_retained_layout(previous, global_id, bounds, window, cx)
                }
                ViewLayout::Kept(layout) => {
                    // The layer is painted afresh after all: the view is
                    // built at the layout it kept.
                    window
                        .layout_engine
                        .as_mut()
                        .unwrap()
                        .release_kept(&layout.keys);
                    self.build_at_layout(
                        Some(layout.root),
                        layout.parent_layout_key,
                        global_id,
                        bounds,
                        window,
                        cx,
                    )
                }
                ViewLayout::Prebuilt(mut prebuilt) => {
                    let prepaint = prebuilt.prepaint(Some(global_id), bounds, window, cx);
                    ViewPrepaint::Prebuilt(Box::new((*prebuilt, prepaint)))
                }
                ViewLayout::Spliced(splice) => {
                    let previous = splice.previous();
                    if window.retained_context_matches(previous, bounds)
                        && window.splice_layout_holds(&splice)
                    {
                        if let Some(prepaint) = window.splice_prepaint(global_id, splice, cx) {
                            return prepaint;
                        }
                    } else {
                        window.abandon_splice(splice, cx);
                    }
                    self.build_at_retained_layout(previous, global_id, bounds, window, cx)
                }
                ViewLayout::Cached {
                    retained: (layout, layout_dependencies),
                } => {
                    // Dirty only because cached views nested in it are: drawn
                    // from last frame around them.
                    if window.dirty_views.contains(&entity_id)
                        && let Some(splice) =
                            window.splice_cached(global_id, bounds, layout.clone(), cx)
                    {
                        let rebuild = window.rebuild_here(
                            self.rebuild,
                            self.cached_style,
                            layout.as_ref().and_then(|layout| layout.parent_layout_key),
                        );
                        if let Some(prepaint) = window.splice_prepaint(global_id, splice, cx) {
                            if let ViewPrepaint::Spliced(spliced) = &prepaint {
                                window.next_frame.retained.records[spliced.index()].rebuild =
                                    rebuild.map(Rc::new);
                            }
                            return prepaint;
                        }
                    }
                    if !window.dirty_views.contains(&entity_id)
                        && let Some(previous) = window.reusable_cached(global_id, cx)
                        && window.retained_context_matches(previous, bounds)
                    {
                        let rebuild = window.rebuild_here(
                            self.rebuild,
                            self.cached_style,
                            layout.as_ref().and_then(|layout| layout.parent_layout_key),
                        );
                        let index = window.reuse_retained_prepaint(previous, false, cx);
                        // Cached paint can survive a changed element path, but
                        // its style node was requested again at the new path.
                        // Keep that node and rebuild location, not the copied
                        // ones which may be released at the end of this frame.
                        let record = &mut window.next_frame.retained.records[index];
                        record.layout = layout;
                        record.rebuild = rebuild.map(Rc::new);
                        return ViewPrepaint::Reused(index);
                    }
                    let start = note_rendering(window, cx, entity_id);
                    let recording = window.begin_retained(global_id, cx);
                    let mut element = self.source.render(window, cx);
                    note_rendered(window, cx, entity_id, start);
                    let render = recording.rendered(cx);
                    element.layout_as_root(bounds.size.into(), window, cx);
                    element.prepaint_at(bounds.origin, window, cx);
                    // Kept so that the view can be built again on its own
                    // at the node it is laid out at, inside a view drawn
                    // around it from last frame.
                    let rebuild = window.rebuild_here(
                        self.rebuild,
                        self.cached_style,
                        layout.as_ref().and_then(|layout| layout.parent_layout_key),
                    );
                    let record = window.finish_retained_prepaint(
                        recording,
                        bounds,
                        layout,
                        Some(layout_dependencies),
                        rebuild,
                        cx,
                    );
                    if let Some(index) = record {
                        window.next_frame.retained.records[index].render_dependencies =
                            Some(render);
                    }
                    ViewPrepaint::Built { element, record }
                }
                ViewLayout::Taken => unreachable!("a view is prepainted once"),
            }
        })
    }

    /// Builds a view whose layout was reused, but which cannot be drawn again
    /// from last frame because it is drawn somewhere else: it moved, or what it
    /// inherits changed. It is laid out at the nodes it kept, which it finds
    /// again as it requests them. Nothing it depends on changed, so it asks
    /// for the layout it had; if it asks for another after all, it is laid out
    /// within the bounds it was given, and on the next frame from scratch.
    #[inline(never)]
    fn build_at_retained_layout(
        &mut self,
        previous: usize,
        global_id: &GlobalElementId,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) -> ViewPrepaint {
        let root = window.retained_layout_root(previous);
        window.release_retained_layout(previous);
        // Where it is drawn has not changed its place in the element tree.
        let parent_layout_key = window.rendered_frame.retained.records[previous]
            .rebuild
            .as_ref()
            .map(|rebuild| rebuild.parent_layout_key());
        self.build_at_layout(root, parent_layout_key, global_id, bounds, window, cx)
    }

    /// Builds a view laid out at `root`, whose nodes were given back, as
    /// [`Self::build_at_retained_layout`] does; `parent_layout_key` keys the
    /// node of the element it hangs off.
    fn build_at_layout(
        &mut self,
        root: Option<LayoutId>,
        parent_layout_key: Option<u64>,
        global_id: &GlobalElementId,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) -> ViewPrepaint {
        let mut layout_recording = window.begin_retained_layout(cx);
        let changes_before = window.layout_changes();
        let remeasures_before = window.layout_remeasures();
        let entity_id = self.entity_id;
        let start = entity_id.map(|entity_id| note_rendering(window, cx, entity_id));
        let source = &mut *self.source;
        let (mut element, layout_id) = window.with_layout_key_of_prepainting_element(|window| {
            let mut element = source.render(window, cx);
            if let (Some(entity_id), Some(start)) = (entity_id, start) {
                note_rendered(window, cx, entity_id, start);
            }
            layout_recording.rendered(cx);
            let layout_id = element.request_layout(window, cx);
            (element, layout_id)
        });
        let unchanged = window.layout_changes() == changes_before;
        let remeasured = window.layout_remeasures() != remeasures_before;
        let (layout, dependencies) = window.finish_retained_layout(layout_recording, layout_id, cx);

        let recording = window.begin_retained(global_id, cx);
        if Some(layout_id) == root {
            // Measurements taken again are laid out again within the view,
            // which is held at its size. Only a layout that changed can
            // change that size, which the next frame lays out from scratch.
            if !unchanged || (remeasured && window.remeasure_changes_layout(layout_id, cx)) {
                window.relayout_in_place(layout_id, bounds.size.into(), cx);
            }
            if !unchanged {
                window.request_animation_frame();
            }
            element.prepaint(window, cx);
        } else {
            element.layout_as_root(bounds.size.into(), window, cx);
            element.prepaint_at(bounds.origin, window, cx);
            window.request_animation_frame();
        }
        let rebuild = window.rebuild_here(self.rebuild, None, parent_layout_key);
        let record = window.finish_retained_prepaint(
            recording,
            bounds,
            layout,
            Some(dependencies),
            rebuild,
            cx,
        );
        ViewPrepaint::Built { element, record }
    }
}

/// Notes that the view `entity_id` begins to render, if it has not yet this
/// frame: see [`RetainedState::rendering_since`]. Returns where in the write
/// generation this render begins.
fn note_rendering(window: &mut Window, cx: &App, entity_id: EntityId) -> u64 {
    let since = cx.entities.write_generation();
    window
        .retained_state
        .rendering_since
        .entry(entity_id)
        .or_insert(since);
    since
}

/// Notes that the `render` of the view `entity_id`, begun at `start` in the
/// write generation, returned: see [`RetainedState::render_writes`].
fn note_rendered(window: &mut Window, cx: &App, entity_id: EntityId, start: u64) {
    let end = cx.entities.write_generation();
    window
        .retained_state
        .render_writes
        .insert(entity_id, start..end);
}

/// Lays the view out as [`crate::Element::request_layout`] does, drawing it
/// again from last frame when it is retained and nothing it depends on
/// changed.
#[inline(always)]
pub(crate) fn request_view_layout<V: View>(
    view: &mut ViewElement<V>,
    global_id: Option<&GlobalElementId>,
    window: &mut Window,
    cx: &mut App,
) -> (LayoutId, ViewLayoutState) {
    #[cfg(feature = "profiler")]
    let start = view.entity_id.map(|_| window.window_profiler.begin_view());
    let (layout_id, layout) = view.erased().request_layout(global_id, window, cx);
    #[cfg(feature = "profiler")]
    end_view_profile(
        view,
        start,
        crate::profiler::ViewPhase::RequestLayout,
        window,
    );
    (layout_id, ViewLayoutState(layout))
}

/// Attributes the time since `start` to the view's type in the window's
/// profiler, as upstream's `ViewElement` does for views with an entity.
#[cfg(feature = "profiler")]
fn end_view_profile<V: View>(
    view: &ViewElement<V>,
    start: Option<gpui_scheduler::Instant>,
    phase: crate::profiler::ViewPhase,
    window: &mut Window,
) {
    if let Some(start) = start {
        window
            .window_profiler
            .end_view(start, view.view_type_name, phase);
    }
}

/// The layout of a cached view laid out as it was, at the style node it had,
/// for a cached view built again inside a view drawn from last frame.
pub(crate) fn cached_layout_state(
    layout: Option<Rc<RetainedLayout>>,
    dependencies: RecordedDependencies,
) -> ViewLayoutState {
    ViewLayoutState(ViewLayout::Cached {
        retained: (layout, dependencies),
    })
}

/// Prepaints the view as [`crate::Element::prepaint`] does, following up on how
/// [`request_view_layout`] laid it out.
#[inline(always)]
pub(crate) fn prepaint_view<V: View>(
    view: &mut ViewElement<V>,
    global_id: Option<&GlobalElementId>,
    bounds: Bounds<Pixels>,
    layout: &mut ViewLayoutState,
    window: &mut Window,
    cx: &mut App,
) -> ViewPrepaintState {
    let layout = mem::replace(&mut layout.0, ViewLayout::Taken);
    #[cfg(feature = "profiler")]
    let start = view.entity_id.map(|_| window.window_profiler.begin_view());
    let prepaint = view
        .erased()
        .prepaint(global_id, bounds, layout, window, cx);
    #[cfg(feature = "profiler")]
    end_view_profile(view, start, crate::profiler::ViewPhase::Prepaint, window);
    ViewPrepaintState(prepaint)
}

/// Paints the view as [`crate::Element::paint`] does.
#[inline(always)]
pub(crate) fn paint_view<V: View>(
    view: &mut ViewElement<V>,
    global_id: Option<&GlobalElementId>,
    prepaint: &mut ViewPrepaintState,
    window: &mut Window,
    cx: &mut App,
) {
    if let Some(entity_id) = view.entity_id {
        // Stateful path.
        #[cfg(feature = "profiler")]
        let start = window.window_profiler.begin_view();
        paint_entity_view(entity_id, global_id, &mut prepaint.0, window, cx);
        #[cfg(feature = "profiler")]
        end_view_profile(view, Some(start), crate::profiler::ViewPhase::Paint, window);
    } else {
        // Stateless path: just paint the element.
        paint_component(std::any::type_name::<V>(), &mut prepaint.0, window, cx);
    }
}

#[inline(never)]
fn paint_entity_view(
    entity_id: EntityId,
    global_id: Option<&GlobalElementId>,
    prepaint: &mut ViewPrepaint,
    window: &mut Window,
    cx: &mut App,
) {
    window.with_rendered_view(entity_id, |window| match prepaint {
        ViewPrepaint::Reused(index) => window.reuse_retained_paint(*index),
        ViewPrepaint::Spliced(spliced) => {
            let global_id = global_id.expect("a view always has an id");
            window.splice_paint(global_id, spliced, cx)
        }
        ViewPrepaint::Prebuilt(prebuilt) => {
            let (prebuilt, prepaint) = &mut **prebuilt;
            prebuilt.paint(global_id, prepaint, window, cx)
        }
        ViewPrepaint::Built {
            element,
            record: None,
        } => element.paint(window, cx),
        ViewPrepaint::Built {
            element,
            record: Some(record),
        } => {
            let global_id = global_id.expect("a view always has an id");
            let recording = window.begin_retained_paint(Some(*record), global_id, cx);
            element.paint(window, cx);
            window.finish_retained_paint(recording, cx);
        }
    });
}

#[inline(never)]
fn paint_component(
    name: &'static str,
    prepaint: &mut ViewPrepaint,
    window: &mut Window,
    cx: &mut App,
) {
    let ViewPrepaint::Built { element, .. } = prepaint else {
        unreachable!("a stateless view is always built");
    };
    window.with_id(
        ElementId::Name(crate::SharedString::new_static(name)),
        |window| {
            element.paint(window, cx);
        },
    );
}
