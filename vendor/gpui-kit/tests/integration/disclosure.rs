use crate::common;
use gpui_kit::component::slider::{Slider, SliderState};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AppContext, Context, Entity, InputEvent as _, Pixels, Point, TestAppContext, TouchDragEvent,
    TouchPhase, Window, div, point, prelude::*, px, size,
};

/// A finger drag reaches elements as `TouchDragEvent`s, not as mouse drags.
fn touch_drag(window: &mut Window, cx: &mut gpui_kit::App, from: Point<Pixels>, to: Point<Pixels>) {
    for (phase, position) in [
        (TouchPhase::Started, from),
        (TouchPhase::Moved, to),
        (TouchPhase::Ended, to),
    ] {
        window.dispatch_event(
            TouchDragEvent {
                phase,
                start_position: from,
                position,
            }
            .to_platform_input(),
            cx,
        );
    }
    window.render_frame(cx);
}

/// A slider under a layer that covers it, as a dialog or sheet would.
struct CoveredSlider {
    slider: Entity<SliderState>,
}
impl Render for CoveredSlider {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .p_4()
            .child(Slider::new(&self.slider).w_64())
            .child(div().id("cover").absolute().inset_0().occlude())
    }
}

#[gpui_kit::test]
fn slider_ignores_touch_drags_on_a_covering_layer(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (handle, _) = common::open_window(cx, Some(size(px(640.), px(600.))), |_, cx| {
        cx.new(|cx| CoveredSlider {
            slider: cx.new(|_| SliderState::new().default_value(20.)),
        })
    });
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let before = window.find(("slider-thumb", 0u32)).bounds();
        let track = window.find("slider-bar-container").bounds();
        touch_drag(
            window,
            cx,
            before.center(),
            point(track.right(), track.center().y),
        );
        assert_eq!(window.find(("slider-thumb", 0u32)).bounds(), before);
    })
    .unwrap();
}
