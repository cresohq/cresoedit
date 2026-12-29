// Modified by Longbridge for gpui-fast.
// Modified for creso-kit; see kit/ORIGIN.md.
//! The wrapper that takes an [`Element`] through its phases: layout, prepaint and paint.

use super::*;

pub(crate) trait ElementObject {
    fn inner_element(&mut self) -> &mut dyn Any;

    fn fast_element_id(&self) -> Option<ElementId>;

    fn request_layout(&mut self, window: &mut Window, cx: &mut App) -> LayoutId;

    fn prepaint(&mut self, window: &mut Window, cx: &mut App);

    fn paint(&mut self, window: &mut Window, cx: &mut App);

    fn layout_as_root(
        &mut self,
        available_space: Size<AvailableSpace>,
        window: &mut Window,
        cx: &mut App,
    ) -> Size<Pixels>;
}

/// A wrapper around an implementer of [`Element`] that allows it to be drawn in a window.
///
/// Its methods are compiled for every type of element, so they hold only the calls of the element
/// itself. What surrounds these calls is in the functions at the end of this file.
pub struct Drawable<E: Element> {
    /// The drawn element.
    pub element: E,
    phase: ElementDrawPhase<E::RequestLayoutState, E::PrepaintState>,
}

#[derive(Default)]
enum ElementDrawPhase<RequestLayoutState, PrepaintState> {
    #[default]
    Start,
    RequestLayout {
        layout: RequestedLayout,
        request_layout: RequestLayoutState,
    },
    Prepaint {
        node_id: DispatchNodeId,
        global_id: Option<GlobalElementId>,
        bounds: Bounds<Pixels>,
        request_layout: RequestLayoutState,
        prepaint: PrepaintState,
    },
    Painted,
}

/// What an element's layout request left for its other phases.
struct RequestedLayout {
    layout_id: LayoutId,
    fast_layout_key: u64,
    global_id: Option<GlobalElementId>,
    /// The space the layout was computed for, once it was, as a root.
    available_space: Option<Size<AvailableSpace>>,
}

/// A wrapper around an implementer of [`Element`] that allows it to be drawn in a window.
impl<E: Element> Drawable<E> {
    pub(crate) fn new(element: E) -> Self {
        Drawable {
            element,
            phase: ElementDrawPhase::Start,
        }
    }

    fn request_layout(&mut self, window: &mut Window, cx: &mut App) -> LayoutId {
        if !matches!(self.phase, ElementDrawPhase::Start) {
            wrong_phase("must call request_layout only once");
        }
        let (fast_layout_key, global_id) = begin_request_layout(self.element.id(), window);
        let (layout_id, request_layout) =
            self.element
                .request_layout(global_id.as_ref(), None, window, cx);
        end_request_layout(global_id.is_some(), window);

        self.phase = ElementDrawPhase::RequestLayout {
            layout: RequestedLayout {
                layout_id,
                fast_layout_key,
                global_id,
                available_space: None,
            },
            request_layout,
        };
        layout_id
    }

    pub(crate) fn prepaint(&mut self, window: &mut Window, cx: &mut App) {
        let ElementDrawPhase::RequestLayout {
            layout,
            mut request_layout,
        } = mem::take(&mut self.phase)
        else {
            wrong_phase("must call request_layout before prepaint");
        };

        push_element_id(self.element.id(), layout.global_id.as_ref(), window);
        let bounds = window.layout_bounds(layout.layout_id);
        let global_id = layout.global_id.as_ref();
        let has_a11y_node = window.a11y.is_active()
            && push_a11y_node(
                global_id,
                self.element.a11y_role(),
                bounds,
                &|node| self.element.write_a11y_info(node),
                self.element.source_location(),
                window,
            );

        let (node_id, scope) = begin_prepaint(layout.fast_layout_key, window);
        let mut prepaint =
            self.element
                .prepaint(global_id, None, bounds, &mut request_layout, window, cx);
        end_prepaint(scope, window);

        if has_a11y_node {
            let source_location = self.element.source_location();
            pop_a11y_node(
                global_id,
                &mut |builder| {
                    self.element.a11y_synthetic_children(&mut prepaint, builder);
                },
                source_location,
                window,
            );
        }
        if global_id.is_some() {
            window.element_id_stack.pop();
        }

        self.phase = ElementDrawPhase::Prepaint {
            node_id,
            global_id: layout.global_id,
            bounds,
            request_layout,
            prepaint,
        };
    }

    pub(crate) fn paint(
        &mut self,
        window: &mut Window,
        cx: &mut App,
    ) -> (E::RequestLayoutState, E::PrepaintState) {
        let ElementDrawPhase::Prepaint {
            node_id,
            global_id,
            bounds,
            mut request_layout,
            mut prepaint,
        } = mem::take(&mut self.phase)
        else {
            wrong_phase("must call prepaint before paint");
        };

        push_element_id(self.element.id(), global_id.as_ref(), window);
        window.next_frame.dispatch_tree.set_active_node(node_id);
        self.element.paint(
            global_id.as_ref(),
            None,
            bounds,
            &mut request_layout,
            &mut prepaint,
            window,
            cx,
        );
        if global_id.is_some() {
            window.element_id_stack.pop();
        }

        self.phase = ElementDrawPhase::Painted;
        (request_layout, prepaint)
    }

    pub(crate) fn layout_as_root(
        &mut self,
        available_space: Size<AvailableSpace>,
        window: &mut Window,
        cx: &mut App,
    ) -> Size<Pixels> {
        if matches!(&self.phase, ElementDrawPhase::Start) {
            self.request_layout(window, cx);
        }
        let ElementDrawPhase::RequestLayout { layout, .. } = &mut self.phase else {
            wrong_phase("cannot measure after painting");
        };
        layout.compute(available_space, window, cx)
    }
}

impl RequestedLayout {
    /// Lays the element out as a root, unless it already is for this space, and returns its size.
    fn compute(
        &mut self,
        available_space: Size<AvailableSpace>,
        window: &mut Window,
        cx: &mut App,
    ) -> Size<Pixels> {
        if self.available_space != Some(available_space) {
            window.compute_layout(self.layout_id, available_space, cx);
            self.available_space = Some(available_space);
        }
        window.layout_bounds(self.layout_id).size
    }
}

// `inline(never)` also makes a crate use the copy for `Div` that this crate has, rather than get
// one of its own.
impl<E> ElementObject for Drawable<E>
where
    E: Element,
    E::RequestLayoutState: 'static,
{
    fn inner_element(&mut self) -> &mut dyn Any {
        &mut self.element
    }

    fn fast_element_id(&self) -> Option<ElementId> {
        self.element.id()
    }

    #[inline(never)]
    fn request_layout(&mut self, window: &mut Window, cx: &mut App) -> LayoutId {
        Drawable::request_layout(self, window, cx)
    }

    #[inline(never)]
    fn prepaint(&mut self, window: &mut Window, cx: &mut App) {
        Drawable::prepaint(self, window, cx);
    }

    #[inline(never)]
    fn paint(&mut self, window: &mut Window, cx: &mut App) {
        Drawable::paint(self, window, cx);
    }

    #[inline(never)]
    fn layout_as_root(
        &mut self,
        available_space: Size<AvailableSpace>,
        window: &mut Window,
        cx: &mut App,
    ) -> Size<Pixels> {
        Drawable::layout_as_root(self, available_space, window, cx)
    }
}

#[cold]
#[inline(never)]
#[track_caller]
fn wrong_phase(message: &str) -> ! {
    panic!("{message}")
}

/// Puts an element with an id on the stack of ids and begins its layout node. Returns the key of
/// the node and the element's global id.
#[inline(never)]
fn begin_request_layout(
    element_id: Option<ElementId>,
    window: &mut Window,
) -> (u64, Option<GlobalElementId>) {
    let fast_layout_key = crate::fast::layout_key::push_layout_key(window, element_id.as_ref());
    let global_id = element_id.map(|element_id| {
        window.element_id_stack.push(element_id);
        crate::fast::global_id::current(window)
    });
    (fast_layout_key, global_id)
}

/// Undoes [`begin_request_layout`].
#[inline(never)]
fn end_request_layout(has_id: bool, window: &mut Window) {
    if has_id {
        window.element_id_stack.pop();
    }
    crate::fast::layout_key::pop_layout_key(window);
}

#[inline(never)]
fn push_element_id(
    element_id: Option<ElementId>,
    global_id: Option<&GlobalElementId>,
    window: &mut Window,
) {
    if let Some(element_id) = element_id {
        window.element_id_stack.push(element_id);
        debug_assert_eq!(&**global_id.unwrap(), &*window.element_id_stack);
    }
}

/// Begins the element's dispatch node, and hangs what it lays out from here on it.
#[inline(never)]
fn begin_prepaint(fast_layout_key: u64, window: &mut Window) -> (DispatchNodeId, (u64, u32)) {
    let node_id = window.next_frame.dispatch_tree.push_node();
    let scope = crate::fast::layout_key::enter_prepaint_scope(window, fast_layout_key);
    (node_id, scope)
}

/// Undoes [`begin_prepaint`].
#[inline(never)]
fn end_prepaint(scope: (u64, u32), window: &mut Window) {
    crate::fast::layout_key::exit_prepaint_scope(window, scope);
    window.next_frame.dispatch_tree.pop_node();
}

/// Adds the element to the accessibility tree if it has an id and a role. Returns whether it did,
/// and [`pop_a11y_node`] has to follow.
#[inline(never)]
#[cfg_attr(not(debug_assertions), expect(unused_variables))]
fn push_a11y_node(
    global_id: Option<&GlobalElementId>,
    role: Option<accesskit::Role>,
    bounds: Bounds<Pixels>,
    write_info: &dyn Fn(&mut accesskit::Node),
    source_location: Option<&'static panic::Location<'static>>,
    window: &mut Window,
) -> bool {
    let (Some(global_id), Some(role)) = (global_id, role) else {
        return false;
    };
    let node_id = global_id.accesskit_node_id();
    let mut node = accesskit::Node::new(role);
    let scale = window.scale_factor();
    node.set_bounds(accesskit::Rect {
        x0: (bounds.origin.x.0 * scale) as f64,
        y0: (bounds.origin.y.0 * scale) as f64,
        x1: ((bounds.origin.x.0 + bounds.size.width.0) * scale) as f64,
        y1: ((bounds.origin.y.0 + bounds.size.height.0) * scale) as f64,
    });
    write_info(&mut node);
    window.a11y.node_bounds.insert(node_id, bounds);
    let pushed = window.a11y.nodes.push(node_id, node);
    #[cfg(debug_assertions)]
    if pushed {
        let view = window
            .a11y
            .view_type_names
            .get(&window.current_view())
            .copied();
        window.a11y.nodes.record_node_info(
            node_id,
            crate::window::a11y::debug::NodeDebugInfo {
                synthetic: false,
                view,
                element_id: global_id.last().map(|id| format!("{id:?}")),
                source_location,
            },
        );
    }
    pushed
}

/// Adds the element's synthetic children to its accessibility node and ends the node.
#[inline(never)]
#[cfg_attr(not(debug_assertions), expect(unused_variables))]
fn pop_a11y_node(
    global_id: Option<&GlobalElementId>,
    add_children: &mut dyn FnMut(&mut A11ySubtreeBuilder),
    source_location: Option<&'static panic::Location<'static>>,
    window: &mut Window,
) {
    if let Some(global_id) = global_id {
        #[cfg(debug_assertions)]
        let creator = crate::window::a11y::debug::NodeCreator {
            view: window
                .a11y
                .view_type_names
                .get(&window.current_view())
                .copied(),
            element_id: global_id.last().map(|id| format!("{id:?}")),
            source_location,
        };
        let mut builder =
            A11ySubtreeBuilder::new(global_id.accesskit_node_id(), &mut window.a11y.nodes);
        #[cfg(debug_assertions)]
        {
            builder = builder.with_creator(creator);
        }
        add_children(&mut builder);
        crate::fast::a11y::finish_synthetic_children(builder);
    }
    window.a11y.nodes.pop();
}
