// Modified for creso-kit; see kit/ORIGIN.md.
use crate::TestSupportExt as _;
use std::{cell::RefCell, rc::Rc};

use gpui::{
    AnyElement, App, ClickEvent, FocusHandle, InteractiveElement as _, IntoElement, KeyBinding,
    KeyDownEvent, MouseButton, ParentElement, Pixels, RenderOnce, Role, SharedString,
    StatefulInteractiveElement as _, StyleRefinement, Styled, Window, anchored, deferred, div,
    point, prelude::FluentBuilder as _, px,
};
use smallvec::SmallVec;

use crate::actions::{Cancel, Confirm};
use crate::{FocusTrapElement as _, StyledExt as _};

const CONTEXT: &str = "Dialog";
type Decision = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App) -> bool>;
type Closed = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;
type CloseRequest = Rc<dyn Fn(bool, &mut Window, &mut App)>;

/// Confirms on an Enter that reached the host with no binding or control acting on it.
///
/// A deeper context can unbind Enter so a focused control gets the key; a
/// focused element that does nothing with it then leaves it to the host. The
/// action goes to the host itself, so a `Confirm` handler between the focused
/// element and the host, such as a popover's, does not take it.
fn confirm_unclaimed_enter(
    host: FocusHandle,
) -> impl Fn(&KeyDownEvent, &mut Window, &mut App) + 'static {
    move |event, window, cx| {
        let keystroke = &event.keystroke;
        if keystroke.key != "enter"
            || keystroke.modifiers.modified()
            || event.prefer_character_input
            || window.default_prevented()
        {
            return;
        }
        cx.stop_propagation();
        let host = host.clone();
        window.defer(cx, move |window, cx| {
            host.dispatch_action(&Confirm { secondary: false }, window, cx);
        });
    }
}

pub fn init(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("escape", Cancel, Some(CONTEXT)),
        KeyBinding::new("enter", Confirm { secondary: false }, Some(CONTEXT)),
    ]);
}

impl Dialog {
    pub fn on_ok(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) -> bool + 'static,
    ) -> Self {
        self.on_ok = Rc::new(handler);
        self
    }

    pub fn on_cancel(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) -> bool + 'static,
    ) -> Self {
        self.on_cancel = Rc::new(handler);
        self
    }

    pub fn on_close(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_close = Rc::new(handler);
        self
    }
}

/// Unstyled modal host owning focus, keyboard actions, dismissal, and callback ordering.
#[derive(IntoElement)]
pub struct Dialog {
    style: StyleRefinement,
    focus: FocusHandle,
    role: Role,
    accessibility_label: Option<SharedString>,
    layer_id: usize,
    layer: usize,
    keyboard: bool,
    overlay_closable: bool,
    topmost: bool,
    dismiss_below_y: Pixels,
    backdrop: Option<AnyElement>,
    popup: Option<AnyElement>,
    children: SmallVec<[AnyElement; 2]>,
    on_ok: Decision,
    on_cancel: Decision,
    on_close: Closed,
    request_close: CloseRequest,
}

macro_rules! dialog_part {
    ($(#[$meta:meta])* $name:ident, $id:literal) => {
        dialog_part!($(#[$meta])* $name, $id, false);
    };
    ($(#[$meta:meta])* $name:ident, $id:literal, $occlude:literal) => {
        $(#[$meta])*
        #[derive(IntoElement)]
        pub struct $name {
            style: StyleRefinement,
            children: SmallVec<[AnyElement; 2]>,
        }

        impl $name {
            pub fn new() -> Self {
                Self {
                    style: StyleRefinement::default(),
                    children: SmallVec::new(),
                }
            }
        }

        impl Default for $name {
            fn default() -> Self {
                Self::new()
            }
        }

        impl Styled for $name {
            fn style(&mut self) -> &mut StyleRefinement {
                &mut self.style
            }
        }

        impl ParentElement for $name {
            fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
                self.children.extend(elements);
            }
        }

        impl RenderOnce for $name {
            fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
                div()
                    .id($id)
                    // The popup sits over the backdrop, whose press dismisses
                    // the dialog, so it keeps presses on itself from falling through.
                    .when($occlude, |this| this.occlude())
                    .children(self.children)
                    .refine_style(&self.style)
            }
        }
    };
}

dialog_part!(
    /// Unstyled backdrop part rendered behind a dialog popup.
    DialogBackdrop,
    "dialog-backdrop"
);

dialog_part!(
    /// Unstyled popup part containing dialog content.
    DialogPopup,
    "dialog-popup",
    true
);

/// Unstyled title slot for a dialog surface.
#[derive(IntoElement)]
pub struct DialogTitle {
    base: gpui::Div,
    style: StyleRefinement,
    children: SmallVec<[AnyElement; 2]>,
}

impl DialogTitle {
    pub fn new() -> Self {
        Self {
            base: div(),
            style: StyleRefinement::default(),
            children: SmallVec::new(),
        }
    }
}

impl Default for DialogTitle {
    fn default() -> Self {
        Self::new()
    }
}
impl Styled for DialogTitle {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}
impl ParentElement for DialogTitle {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}
impl RenderOnce for DialogTitle {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        self.base
            .id("dialog-title")
            .children(self.children)
            .refine_style(&self.style)
    }
}

/// Wrapper that dispatches the dialog cancel action when activated.
#[derive(IntoElement)]
pub struct DialogClose {
    style: StyleRefinement,
    children: SmallVec<[AnyElement; 1]>,
    trigger: Option<AnyElement>,
    /// The focus node activation dispatches from, filled at render and read
    /// when clicked, so the trigger built earlier reaches it too.
    anchor: Rc<RefCell<Option<FocusHandle>>>,
}

impl DialogClose {
    pub fn new() -> Self {
        Self {
            style: StyleRefinement::default(),
            children: SmallVec::new(),
            trigger: None,
            anchor: Rc::default(),
        }
    }

    /// Styles a button with the accessible name "Close" and cancel activation.
    ///
    /// The supplied button already supports pointer, keyboard, and accessibility
    /// activation. The builder only needs to supply presentation.
    /// The wrapper does not also handle clicks when a trigger is supplied.
    pub fn trigger<E: IntoElement>(mut self, build: impl FnOnce(crate::Button) -> E) -> Self {
        let anchor = self.anchor.clone();
        let button = crate::Button::new("close")
            .accessibility_label("Close")
            .on_click(move |_, window, cx| Self::activate(&anchor, window, cx));
        self.trigger = Some(build(button).into_any_element());
        self
    }

    /// Dispatches [`Cancel`] from the control's own focus node, so it reaches
    /// the dialog the control sits in whatever holds focus at that moment: a
    /// surface that keeps taking focus back (a native web view, an
    /// always-on-top window) would otherwise leave the control inert.
    fn activate(anchor: &RefCell<Option<FocusHandle>>, window: &mut Window, cx: &mut App) {
        // Clone out before dispatching so the dialog's handlers never run
        // while the cell is borrowed.
        let anchor = anchor.borrow().clone();
        match anchor {
            Some(anchor) => anchor.dispatch_action(&Cancel, window, cx),
            None => window.dispatch_action(Box::new(Cancel), cx),
        }
    }
}
impl Default for DialogClose {
    fn default() -> Self {
        Self::new()
    }
}
impl ParentElement for DialogClose {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}
impl Styled for DialogClose {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}
impl RenderOnce for DialogClose {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let anchor = window
            .use_keyed_state("dialog-close-anchor", cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone();
        *self.anchor.borrow_mut() = Some(anchor.clone());
        let cell = self.anchor;
        div()
            .id("dialog-close")
            // A zero-size, out-of-flow node that tracks the anchor: it is never
            // hovered, so it takes no focus on its own and does not enter the
            // Tab order, but it sits inside this dialog's dispatch path.
            .child(div().absolute().size_0().track_focus(&anchor))
            .when(self.trigger.is_none(), |this| {
                this.on_click(move |_, window, cx| Self::activate(&cell, window, cx))
            })
            .children(self.trigger)
            .children(self.children)
            .refine_style(&self.style)
    }
}

impl Dialog {
    pub fn new(cx: &mut App) -> Self {
        Self {
            style: StyleRefinement::default(),
            focus: cx.focus_handle(),
            role: Role::Dialog,
            accessibility_label: None,
            layer_id: 0,
            layer: 0,
            keyboard: true,
            overlay_closable: true,
            topmost: true,
            dismiss_below_y: px(0.),
            backdrop: None,
            popup: None,
            children: SmallVec::new(),
            on_ok: Rc::new(|_, _, _| true),
            on_cancel: Rc::new(|_, _, _| true),
            on_close: Rc::new(|_, _, _| {}),
            request_close: Rc::new(|_, _, _| {}),
        }
    }

    pub fn backdrop(mut self, element: impl IntoElement) -> Self {
        self.backdrop = Some(element.into_any_element());
        self
    }
    pub fn popup(mut self, element: impl IntoElement) -> Self {
        self.popup = Some(element.into_any_element());
        self
    }
    pub fn close_on_escape(mut self, value: bool) -> Self {
        self.keyboard = value;
        self
    }
    pub fn close_on_backdrop_press(mut self, value: bool) -> Self {
        self.overlay_closable = value;
        self
    }
    pub fn dismiss_below_y(mut self, value: Pixels) -> Self {
        self.dismiss_below_y = value;
        self
    }
    /// Names the dialog for accessibility clients (its title, typically).
    pub fn accessibility_label(mut self, label: impl Into<SharedString>) -> Self {
        self.accessibility_label = Some(label.into());
        self
    }
    #[doc(hidden)]
    pub fn stacked_layer(mut self, id: usize, index: usize, topmost: bool) -> Self {
        self.layer_id = id;
        self.layer = index;
        self.topmost = topmost;
        self
    }
    #[doc(hidden)]
    pub fn focus_handle(mut self, value: FocusHandle) -> Self {
        self.focus = value;
        self
    }
    #[doc(hidden)]
    pub fn request_close(
        mut self,
        handler: impl Fn(bool, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.request_close = Rc::new(handler);
        self
    }
}

impl Styled for Dialog {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}
impl ParentElement for Dialog {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for Dialog {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let request_close = self.request_close;
        let cancel = self.on_cancel.clone();
        let confirm = self.on_ok.clone();
        let closed = self.on_close.clone();
        let overlay_closable = self.overlay_closable && self.topmost;
        let dismiss_below_y = self.dismiss_below_y;
        let viewport = window.viewport_size();
        let layer_base = crate::popup::dialog_layer_base(self.layer);

        deferred(
            anchored()
                .position(point(px(0.), px(0.)))
                .child(crate::popup::LayerScope {
                    base: layer_base,
                    inner: div()
                        .id(("dialog-host", self.layer_id))
                        .test_support()
                        .absolute()
                        .top_0()
                        .left_0()
                        .w(viewport.width)
                        .h(viewport.height)
                        // A popup in normal flow lands centered; `refine_style`
                        // below lets the caller lay the host out differently.
                        .flex()
                        .items_center()
                        .justify_center()
                        .role(self.role)
                        .when_some(self.accessibility_label.clone(), |this, label| {
                            this.aria_label(label)
                        })
                        // GPUI has no `aria_modal` setter. Modal tells assistive
                        // technology that content outside the dialog is inert; only
                        // the topmost dialog is, so a stacked alert also leaves the
                        // dialog below it out of reach.
                        .when(self.topmost, |this| {
                            this.a11y_synthetic_children(|builder| {
                                builder.parent_node().set_modal()
                            })
                        })
                        .track_focus(&self.focus)
                        .focus_trap(format!("dialog-{}", self.layer_id), &self.focus)
                        .when(self.keyboard, |this| {
                            this.key_context(CONTEXT)
                                .on_key_down(confirm_unclaimed_enter(self.focus.clone()))
                        })
                        .map(|this| {
                            let request_cancel = request_close.clone();
                            let request_confirm = request_close.clone();
                            let closed_cancel = closed.clone();
                            this.on_action(move |_: &Cancel, window, cx| {
                                let event = ClickEvent::default();
                                if cancel(&event, window, cx) {
                                    request_cancel(false, window, cx);
                                    closed_cancel(&event, window, cx);
                                }
                            })
                            .on_action(
                                move |_: &Confirm, window, cx| {
                                    let event = ClickEvent::default();
                                    if confirm(&event, window, cx) {
                                        request_confirm(true, window, cx);
                                        closed(&event, window, cx);
                                    }
                                },
                            )
                        })
                        .when_some(self.backdrop, |this, backdrop| {
                            let cancel = self.on_cancel.clone();
                            let closed = self.on_close.clone();
                            let request_close = request_close.clone();
                            this.child(
                                div()
                                    // The backdrop covers the host, so a caller's
                                    // `absolute()` surface has a box to fill.
                                    .absolute()
                                    .inset_0()
                                    .on_any_mouse_down(move |event, window, cx| {
                                        if event.position.y < dismiss_below_y {
                                            return;
                                        }
                                        let button = event.button;
                                        cx.stop_propagation();
                                        let event = ClickEvent::default();
                                        if button == MouseButton::Left
                                            && overlay_closable
                                            && cancel(&event, window, cx)
                                        {
                                            request_close(false, window, cx);
                                            closed(&event, window, cx);
                                        }
                                    })
                                    .child(backdrop),
                            )
                        })
                        .children(self.popup)
                        .children(self.children)
                        .refine_style(&self.style)
                        .into_any_element(),
                }),
        )
        // Above every popup of the window content and of the dialogs below
        // it; the popups rendered inside resolve their priority above this.
        .with_priority(layer_base + 10)
        .into_any_element()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use gpui::{Context, Render, point};
    use std::{cell::Cell, rc::Rc};

    /// Whether a dialog is shown, kept by the application as the window's
    /// root does.
    #[derive(Clone)]
    pub(crate) struct Shown(Rc<Cell<bool>>);

    impl Shown {
        pub(crate) fn new(shown: bool) -> Self {
            Self(Rc::new(Cell::new(shown)))
        }

        pub(crate) fn is_open(&self) -> bool {
            self.0.get()
        }

        pub(crate) fn open(&self, window: &mut Window) {
            self.0.set(true);
            window.refresh();
        }

        /// `dialog` while it is shown, hidden once it asks to close.
        pub(crate) fn show(&self, dialog: Dialog) -> Option<Dialog> {
            let shown = self.0.clone();
            self.is_open().then(|| {
                dialog.request_close(move |_, window, _| {
                    shown.set(false);
                    window.refresh();
                })
            })
        }
    }

    struct LayeredPopovers {
        dialog: Shown,
        background_clicks: Rc<Cell<usize>>,
        inner_clicks: Rc<Cell<usize>>,
    }

    fn clicking_popover(
        id: &'static str,
        selector: &'static str,
        color: gpui::Hsla,
        clicks: Rc<Cell<usize>>,
    ) -> crate::Popover {
        crate::Popover::new(id)
            .overlay_closable(false)
            .trigger_with(move |_, _, _| {
                div()
                    .debug_selector(move || format!("{selector}-trigger"))
                    .size(px(40.))
                    .into_any_element()
            })
            .content(move |_, _, _| {
                let clicks = clicks.clone();
                div()
                    .debug_selector(move || selector.into())
                    .size(px(80.))
                    .bg(color)
                    .on_mouse_down(MouseButton::Left, move |_, _, _| {
                        clicks.set(clicks.get() + 1);
                    })
            })
    }

    impl Render for LayeredPopovers {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .size_full()
                .child(clicking_popover(
                    "background",
                    "background-popover",
                    gpui::red(),
                    self.background_clicks.clone(),
                ))
                .children(
                    self.dialog.show(
                        Dialog::new(cx)
                            .backdrop(
                                div()
                                    .debug_selector(|| "backdrop".into())
                                    .absolute()
                                    .size_full()
                                    .bg(gpui::blue())
                                    .occlude(),
                            )
                            .popup(DialogPopup::new().size(px(200.)).child(clicking_popover(
                                "inner",
                                "inner-popover",
                                gpui::green(),
                                self.inner_clicks.clone(),
                            ))),
                    ),
                )
        }
    }

    fn quad_index(cx: &mut gpui::VisualTestContext, color: gpui::Hsla) -> usize {
        let quads = cx.update(|window, _| window.painted_quads());
        quads
            .iter()
            .position(|quad| quad.background.as_solid() == Some(color))
            .expect("the surface is painted")
    }

    #[gpui::test]
    fn modal_dialog_covers_a_popover_opened_before_it(cx: &mut gpui::TestAppContext) {
        cx.update(crate::init);
        let dialog = Shown::new(false);
        let background_clicks = Rc::new(Cell::new(0));
        let inner_clicks = Rc::new(Cell::new(0));
        let (_, cx) = cx.add_window_view({
            let dialog = dialog.clone();
            let background_clicks = background_clicks.clone();
            let inner_clicks = inner_clicks.clone();
            move |_, _| LayeredPopovers {
                dialog,
                background_clicks,
                inner_clicks,
            }
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));

        cx.simulate_click(point(px(20.), px(20.)), Default::default());
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let background = cx
            .debug_bounds("background-popover")
            .expect("the background popover opens");

        cx.update(|window, _| dialog.open(window));
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(dialog.is_open());
        let backdrop = cx.debug_bounds("backdrop").unwrap();
        assert!(backdrop.contains(&background.center()));
        assert!(quad_index(cx, gpui::red()) < quad_index(cx, gpui::blue()));

        cx.simulate_click(background.center(), Default::default());
        assert_eq!(background_clicks.get(), 0, "the backdrop blocks it");

        // A popover the dialog opens itself still paints and takes input
        // above the dialog.
        let trigger = cx.debug_bounds("inner-popover-trigger").unwrap();
        cx.simulate_click(trigger.center(), Default::default());
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let inner = cx
            .debug_bounds("inner-popover")
            .expect("the dialog's popover opens");
        assert!(quad_index(cx, gpui::green()) > quad_index(cx, gpui::blue()));
        cx.simulate_click(inner.center(), Default::default());
        assert_eq!(inner_clicks.get(), 1);
        assert_eq!(background_clicks.get(), 0);
    }

    #[gpui::test]
    fn a_dialog_takes_an_accessible_name(cx: &mut gpui::TestAppContext) {
        struct Named;
        impl Render for Named {
            fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                div().child(
                    Dialog::new(cx)
                        .accessibility_label("Discard draft?")
                        .popup(div().size(px(10.))),
                )
            }
        }
        cx.update(crate::init);
        let (_, cx) = cx.add_window_view(|_, _| Named);
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let dialog = cx.update(|window, _| {
            crate::test_support::snapshots(window)
                .into_iter()
                .find(|node| node.role() == Some(Role::Dialog))
                .expect("a dialog node")
        });
        assert_eq!(dialog.label(), Some("Discard draft?"));
    }

    #[gpui::test]
    fn close_trigger_supplies_accessible_button(cx: &mut gpui::TestAppContext) {
        use gpui::{Element as _, accesskit, canvas};
        use std::sync::{Arc, Mutex};

        struct Probe(Arc<Mutex<Option<accesskit::Node>>>);
        impl Render for Probe {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                let captured = self.0.clone();
                canvas(
                    move |_, window, cx| {
                        DialogClose::new().trigger(|button| {
                            let element = button.render(window, cx).into_element();
                            let mut node = accesskit::Node::new(element.a11y_role().unwrap());
                            element.write_a11y_info(&mut node);
                            *captured.lock().unwrap() = Some(node);
                            element
                        });
                    },
                    |_, _, _, _| {},
                )
            }
        }

        let captured = Arc::new(Mutex::new(None));
        let result = captured.clone();
        let (_, cx) = cx.add_window_view(move |_, _| Probe(captured));
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let node = result.lock().unwrap().take().unwrap();
        assert_eq!(node.role(), Role::Button);
        assert_eq!(node.label(), Some("Close"));
        assert!(node.supports_action(accesskit::Action::Click));
    }

    #[gpui::test]
    fn close_trigger_activates_once_and_respects_cancel_veto(cx: &mut gpui::TestAppContext) {
        use gpui::{KeyDownEvent, KeyUpEvent, Keystroke};

        struct Harness {
            focus: FocusHandle,
            button_focus: FocusHandle,
            handle: Shown,
            attempts: Rc<Cell<usize>>,
        }
        impl Render for Harness {
            fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                let attempts = self.attempts.clone();
                let button_focus = self.button_focus.clone();
                div().children(
                    self.handle.show(
                        Dialog::new(cx)
                            .focus_handle(self.focus.clone())
                            .on_cancel(move |_, _, _| {
                                attempts.set(attempts.get() + 1);
                                attempts.get() > 1
                            })
                            .popup(DialogClose::new().trigger(move |button| {
                                button.size(px(100.)).track_focus(&button_focus)
                            })),
                    ),
                )
            }
        }

        cx.update(crate::init);
        let handle = Shown::new(true);
        let attempts = Rc::new(Cell::new(0));
        let (view, cx) = cx.add_window_view({
            let handle = handle.clone();
            let attempts = attempts.clone();
            move |_, cx| Harness {
                focus: cx.focus_handle(),
                button_focus: cx.focus_handle(),
                handle,
                attempts,
            }
        });
        let viewport = cx.update(|window, cx| {
            view.read(cx).focus.clone().focus(window, cx);
            window.draw(cx).clear(cx);
            window.viewport_size()
        });
        let popup_center = point(viewport.width / 2., viewport.height / 2.);
        cx.simulate_click(popup_center, Default::default());
        cx.run_until_parked();
        assert_eq!(attempts.get(), 1);
        assert!(handle.is_open(), "on_cancel can veto pointer dismissal");

        cx.update(|window, cx| {
            view.read(cx).button_focus.clone().focus(window, cx);
            window.draw(cx).clear(cx);
        });
        let keystroke = Keystroke::parse("space").unwrap();
        cx.simulate_event(KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held: false,
            prefer_character_input: false,
        });
        cx.simulate_event(KeyUpEvent { keystroke });
        cx.run_until_parked();
        assert_eq!(attempts.get(), 2);
        assert!(!handle.is_open(), "Space uses the same cancel decision");
    }

    /// The backdrop is the dimming surface every caller hands over as an
    /// `absolute()` element, so it has to have the host's box to resolve
    /// against — a collapsed wrapper leaves it zero-sized and invisible.
    #[gpui::test]
    fn the_backdrop_fills_the_host(cx: &mut gpui::TestAppContext) {
        use gpui::{Bounds, canvas};
        use std::cell::Cell;

        struct Harness {
            focus: FocusHandle,
            bounds: Rc<Cell<Bounds<Pixels>>>,
        }
        impl Render for Harness {
            fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                let bounds = self.bounds.clone();
                Dialog::new(cx)
                    .focus_handle(self.focus.clone())
                    .backdrop(
                        canvas(
                            move |bounds_of_backdrop, _, _| bounds.set(bounds_of_backdrop),
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .size_full(),
                    )
                    .popup(div().size(px(100.)))
            }
        }

        cx.update(crate::init);
        let bounds = Rc::new(Cell::new(Bounds::default()));
        let (_, cx) = cx.add_window_view({
            let bounds = bounds.clone();
            move |_, cx| Harness {
                focus: cx.focus_handle(),
                bounds,
            }
        });
        let viewport = cx.update(|window, cx| {
            let viewport = window.viewport_size();
            window.draw(cx).clear(cx);
            viewport
        });

        assert_eq!(
            bounds.get().size,
            viewport,
            "a zero-sized backdrop paints no overlay behind the dialog"
        );
    }

    /// The backdrop sits under the popup, so a press on the popup must not
    /// reach it and dismiss the dialog.
    #[gpui::test]
    fn pressing_the_popup_does_not_dismiss(cx: &mut gpui::TestAppContext) {
        struct Harness(Shown);
        impl Render for Harness {
            fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                div().children(
                    self.0.show(
                        Dialog::new(cx)
                            .backdrop(div().absolute().size_full())
                            .popup(DialogPopup::new().size(px(100.))),
                    ),
                )
            }
        }

        cx.update(crate::init);
        let handle = Shown::new(true);
        let (_, cx) = cx.add_window_view({
            let handle = handle.clone();
            move |_, _| Harness(handle)
        });
        let viewport = cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.viewport_size()
        });

        cx.simulate_click(
            point(viewport.width / 2., viewport.height / 2.),
            Default::default(),
        );
        assert!(
            handle.is_open(),
            "a press on the popup keeps the dialog open"
        );

        cx.simulate_click(point(px(5.), px(5.)), Default::default());
        assert!(!handle.is_open(), "a press on the backdrop still dismisses");
    }

    #[gpui::test]
    fn the_popup_is_centered_by_default(cx: &mut gpui::TestAppContext) {
        use gpui::{Bounds, canvas};
        use std::cell::Cell;

        struct Harness(Rc<Cell<Bounds<Pixels>>>);
        impl Render for Harness {
            fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                let bounds = self.0.clone();
                Dialog::new(cx).popup(
                    canvas(move |popup, _, _| bounds.set(popup), |_, _, _, _| {}).size(px(100.)),
                )
            }
        }

        cx.update(crate::init);
        let bounds = Rc::new(Cell::new(Bounds::default()));
        let (_, cx) = cx.add_window_view({
            let bounds = bounds.clone();
            move |_, _| Harness(bounds)
        });
        let viewport = cx.update(|window, cx| {
            let viewport = window.viewport_size();
            window.draw(cx).clear(cx);
            viewport
        });

        assert_eq!(
            bounds.get().center(),
            point(viewport.width / 2., viewport.height / 2.)
        );
    }
}
