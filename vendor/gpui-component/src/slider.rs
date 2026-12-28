use std::sync::Arc;

use crate::{ActiveTheme, StyledExt, ThemeStyled as _};
#[allow(deprecated)]
pub use gpui_base::slider::{SliderEvent, SliderState, SliderValue};
use gpui_base::{
    LogicalStyledExt as _, Slider as BaseSlider, SliderIndicator, SliderThumb, SliderTrack, spring,
};

use gpui::{
    App, Background, Corners, DefiniteLength, ElementId, Entity, EntityId, Hsla,
    InteractiveElement as _, IntoElement, MouseButton, ParentElement as _, Pixels, Rems,
    RenderOnce, StatefulInteractiveElement as _, StyleRefinement, Styled, Window, div,
    prelude::FluentBuilder as _, px, relative, rems,
};

/// Offset that centers the 1rem thumb across the 0.375rem bar.
const THUMB_CROSS_OFFSET: Rems = rems(-0.3125);
/// Offset that centers the 1rem thumb on its value along the bar.
const THUMB_MAIN_OFFSET: Rems = rems(-0.5);
/// Width of the translucent ring that grows outside a hovered thumb.
const THUMB_RING_WIDTH: Pixels = px(3.);
/// Opacity of the fully grown thumb ring.
const THUMB_RING_OPACITY: f32 = 0.5;
/// The animated hover ring of one thumb.
struct ThumbRing {
    interaction: Entity<ThumbInteraction>,
    width: Pixels,
    color: Hsla,
}

/// Pointer state of one thumb, written by its own listeners and read on the
/// next frame to size the ring.
#[derive(Default)]
struct ThumbInteraction {
    hovered: bool,
    pressed: bool,
}

impl ThumbInteraction {
    /// The ring shows while the pointer is over the thumb, and stays while the
    /// thumb is dragged: dragging moves the thumb under the pointer, so hover
    /// alone drops out for a frame on every move and the ring would flicker.
    fn is_active(&self) -> bool {
        self.hovered || self.pressed
    }
}

impl ThumbRing {
    /// Samples the ring for the `start` or end thumb of the slider `id`. The ring
    /// also shows while the thumb is `focused`: the one the keys move.
    fn new(
        id: EntityId,
        start: bool,
        focused: bool,
        color: Hsla,
        window: &mut Window,
        cx: &mut App,
    ) -> Self {
        let channel = if start { "start" } else { "end" };
        let interaction = window.use_keyed_state(
            ElementId::NamedChild(Arc::new(("slider-thumb-ring", id).into()), channel.into()),
            cx,
            |_, _| ThumbInteraction::default(),
        );
        let progress = spring(
            (("slider-thumb-ring", id), channel),
            if focused || interaction.read(cx).is_active() {
                1.
            } else {
                0.
            },
            cx.theme().motion_tokens().spring_control,
            window,
            cx,
        );

        Self {
            interaction,
            width: THUMB_RING_WIDTH * progress,
            color: color.alpha(THUMB_RING_OPACITY * progress),
        }
    }

    /// Returns a listener that records whether the thumb is being pressed.
    fn press_listener<E>(&self, pressed: bool) -> impl Fn(&E, &mut Window, &mut App) + use<E> {
        let interaction = self.interaction.clone();
        move |_, _, cx| {
            interaction.update(cx, |interaction, cx| {
                if interaction.pressed != pressed {
                    interaction.pressed = pressed;
                    cx.notify();
                }
            });
        }
    }
}

/// A Slider element.
#[derive(IntoElement)]
pub struct Slider {
    state: Entity<SliderState>,
    style: StyleRefinement,
}

impl Slider {
    /// Create a new [`Slider`] element bind to the [`SliderState`].
    pub fn new(state: &Entity<SliderState>) -> Self {
        Self {
            state: state.clone(),
            style: StyleRefinement::default(),
        }
    }
}

impl Styled for Slider {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for Slider {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = self.state.read(cx);
        let is_range = state.value().is_range();
        let percentage = state.percentage();
        let (bar_start, bar_end) = (relative(percentage.start), relative(1. - percentage.end));
        let rem_size = window.rem_size();

        let bar_color = self
            .style
            .background
            .clone()
            .and_then(|bg| bg.color())
            .unwrap_or(cx.theme().tokens.slider_bar.into());
        let thumb_bg: Background = self
            .style
            .text
            .color
            .map(Into::into)
            .unwrap_or_else(|| cx.theme().tokens.slider_thumb.into());
        let corner_radii = self.style.corner_radii.clone();
        // The track is a pill by default, and square when the theme squares its
        // corners. A caller's own corner radii still win.
        let default_radius = cx.theme().radius_full();
        let radius = Corners {
            top_left: corner_radii
                .top_left
                .map(|v| v.to_pixels(rem_size))
                .unwrap_or(default_radius),
            top_right: corner_radii
                .top_right
                .map(|v| v.to_pixels(rem_size))
                .unwrap_or(default_radius),
            bottom_left: corner_radii
                .bottom_left
                .map(|v| v.to_pixels(rem_size))
                .unwrap_or(default_radius),
            bottom_right: corner_radii
                .bottom_right
                .map(|v| v.to_pixels(rem_size))
                .unwrap_or(default_radius),
        };

        let ring_color = cx.theme().ring;
        let entity_id = self.state.entity_id();
        let focus_handle = window
            .use_keyed_state(("slider-focus", entity_id), cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone();
        let is_focused = focus_handle.is_focused(window);
        let start_ring =
            is_range.then(|| ThumbRing::new(entity_id, true, false, ring_color, window, cx));
        // The keys move the end thumb, so it carries the focus ring.
        let end_ring = ThumbRing::new(entity_id, false, is_focused, ring_color, window, cx);

        let thumb = |position: DefiniteLength, start: bool, ring: ThumbRing| {
            SliderThumb::new(&self.state)
                .start(start)
                .absolute()
                // In rems, like the thumb (`size_4`) and the bar (`h_1p5`)
                // they center it on, so they hold at any rem size.
                .top(THUMB_CROSS_OFFSET)
                .inset_s(position, cx)
                .ms(THUMB_MAIN_OFFSET, cx)
                .flex()
                .items_center()
                .justify_center()
                .flex_shrink_0()
                .rounded_full_style(cx)
                .bg(bar_color.opacity(0.5))
                .size_4()
                .p(px(1.))
                .on_hover({
                        let interaction = ring.interaction.clone();
                        move |entered, _, cx| {
                            let entered = *entered;
                            interaction.update(cx, |interaction, cx| {
                                if interaction.hovered != entered {
                                    interaction.hovered = entered;
                                    cx.notify();
                                }
                            });
                        }
                    })
                    // The base thumb stops propagation on mouse down to own
                    // the drag, so the press is read in the capture phase.
                    .capture_any_mouse_down(ring.press_listener(true))
                    .capture_any_mouse_up(ring.press_listener(false))
                    .on_mouse_up_out(MouseButton::Left, ring.press_listener(false))
                // The ring grows outward from the thumb's edge: inset by
                // its own width so its inner edge sits flush against it.
                .child(
                    div()
                        .flex_none()
                        .absolute()
                        .top(-ring.width)
                        .left(-ring.width)
                        .right(-ring.width)
                        .bottom(-ring.width)
                        .rounded_full_style(cx)
                        .border(ring.width)
                        .border_color(ring.color),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .size_full()
                        .rounded_full_style(cx)
                        .bg(thumb_bg),
                )
        };

        BaseSlider::new(&self.state)
            .track_focus(&focus_handle.tab_index(0).tab_stop(true))
            .flex()
            .flex_1()
            .items_center()
            .justify_center()
            .w_full()
            .refine_style(&self.style)
            .bg(cx.theme().transparent)
            .text_color(cx.theme().foreground)
            .child(
                SliderTrack::new(&self.state)
                    .flex()
                    .items_center()
                    .h_6()
                    .w_full()
                    .flex_shrink_0()
                    .child(
                        SliderIndicator::new(&self.state)
                            .relative()
                            .w_full()
                            .h_1p5()
                            .bg(bar_color.opacity(0.2))
                            .active(|this| this.bg(bar_color.opacity(0.4)))
                            .corner_radii(radius)
                            .child(
                                div()
                                    .absolute()
                                    // The fill runs from the start edge: the right in RTL.
                                    .h_full()
                                    .inset_s(bar_start, cx)
                                    .inset_e(bar_end, cx)
                                    .bg(bar_color)
                                    .rounded_full_style(cx),
                            )
                            .when_some(start_ring, |this, ring| {
                                this.child(thumb(relative(percentage.start), true, ring))
                            })
                            .child(thumb(relative(percentage.end), false, end_ring)),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use gpui::{AppContext as _, Context, Modifiers, Render, TestAppContext, point};

    use super::*;

    struct Harness {
        state: Entity<SliderState>,
    }

    impl Render for Harness {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().w(px(100.)).h(px(24.)).child(Slider::new(&self.state))
        }
    }

    fn harness(cx: &mut TestAppContext) -> (&mut gpui::VisualTestContext, Entity<SliderState>) {
        harness_at(cx, 0.)
    }

    fn harness_at(
        cx: &mut TestAppContext,
        value: f32,
    ) -> (&mut gpui::VisualTestContext, Entity<SliderState>) {
        cx.update(crate::theme::init);
        let state = cx.new(|_| SliderState::new().default_value(value));
        let result = state.clone();
        let (_, cx) = cx.add_window_view(move |_, _| Harness { state });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        (cx, result)
    }

    /// The end thumb's size, and how far its center stands from the slider
    /// root's left edge.
    fn end_thumb(window: &Window, state: &Entity<SliderState>) -> (gpui::Size<Pixels>, Pixels) {
        use gpui_base::test_support as observation;

        let root = observation::find(window, &[], &("slider", state.entity_id()).into())
            .expect("the slider root is observed");
        let thumb = observation::find(window, &[], &("slider-thumb", 0u32).into())
            .expect("the end thumb is observed");
        (
            thumb.bounds().size,
            thumb.bounds().center().x - root.bounds().left(),
        )
    }

    // The observation helpers come from gpui-base's `test_support` module,
    // which exists only with the `test-support` feature.
    #[gpui::test]
    fn pointer_updates_the_migrated_state(cx: &mut TestAppContext) {
        let (cx, state) = harness(cx);
        cx.simulate_click(point(px(50.), px(12.)), Modifiers::default());
        cx.update(|_, cx| assert!((state.read(cx).value().end() - 50.).abs() < 1.));
    }

    /// Moves focus as Tab does, then presses `keys`.
    fn tab_then_press(cx: &mut gpui::VisualTestContext, keys: &str) {
        cx.update(|window, cx| {
            window.focus_next(cx);
            window.draw(cx).clear(cx);
        });
        cx.simulate_keystrokes(keys);
    }

    #[gpui::test]
    fn tab_reaches_the_slider_and_keys_step_it(cx: &mut TestAppContext) {
        let (cx, state) = harness(cx);
        tab_then_press(cx, "right right");
        cx.update(|_, cx| assert_eq!(state.read(cx).value(), SliderValue::Single(2.)));
        cx.simulate_keystrokes("end");
        cx.update(|_, cx| assert_eq!(state.read(cx).value(), SliderValue::Single(100.)));
    }
}
