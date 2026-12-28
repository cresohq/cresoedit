//! Zooming and moving an image with the mouse; checks the layout, not render counts.

use std::path::PathBuf;

use creso_kit::{
    Bounds, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point,
    ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext, point, px,
};

use super::super::fixture::{Harness, OpenFile};

/// Where `position` lies in the image, as a fraction of its size.
fn share(image: Bounds<Pixels>, position: Point<Pixels>) -> (f32, f32) {
    (
        (position.x - image.origin.x) / image.size.width,
        (position.y - image.origin.y) / image.size.height,
    )
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn zooming_and_dragging_an_image(cx: &TestAppContext) {
    let harness = Harness::boot("zooming_and_dragging_an_image", OpenFile::Main, cx);
    let icon = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../assets/branding/app-icons/creso-sand.png");
    harness.update_workspace(cx, |workspace, window, cx| {
        workspace.open_paths_async(vec![icon], window, cx);
    });
    cx.run_until_parked();
    let mut cx = VisualTestContext::from_window(harness.window, cx);
    let bounds = |cx: &mut VisualTestContext, name: &'static str| {
        cx.run_until_parked();
        let bounds = cx.debug_bounds(name);
        assert!(bounds.is_some(), "{name} is not shown");
        bounds.unwrap_or_default()
    };
    let area = bounds(&mut cx, "image-preview-area");
    let fitted = bounds(&mut cx, "image-preview");
    let pointer = point(
        area.origin.x + area.size.width * 0.3,
        area.origin.y + area.size.height * 0.7,
    );

    // Wheel up: larger, and the same spot stays under the pointer.
    for _ in 0..5 {
        cx.simulate_event(ScrollEvent {
            position: pointer,
            delta: ScrollDelta::Lines(point(0.0, 1.0)),
            ..ScrollEvent::default()
        });
    }
    let zoomed = bounds(&mut cx, "image-preview");
    assert!(zoomed.size.width > fitted.size.width * 1.5, "{zoomed:?}");
    let (before, after) = (share(fitted, pointer), share(zoomed, pointer));
    assert!(
        (before.0 - after.0).abs() < 0.005 && (before.1 - after.1).abs() < 0.005,
        "{before:?} moved to {after:?}"
    );

    // Dragging moves the image by the pointer's travel.
    let target = point(pointer.x + px(30.0), pointer.y - px(20.0));
    cx.simulate_event(MouseDownEvent {
        position: pointer,
        button: MouseButton::Left,
        modifiers: Modifiers::default(),
        click_count: 1,
        first_mouse: false,
    });
    cx.simulate_event(MouseMoveEvent {
        position: target,
        pressed_button: Some(MouseButton::Left),
        modifiers: Modifiers::default(),
    });
    cx.simulate_event(MouseUpEvent {
        position: target,
        button: MouseButton::Left,
        modifiers: Modifiers::default(),
        click_count: 1,
    });
    let dragged = bounds(&mut cx, "image-preview");
    let travel = dragged.origin - zoomed.origin;
    assert!(
        (f32::from(travel.x) - 30.0).abs() < 1.5 && (f32::from(travel.y) + 20.0).abs() < 1.5,
        "the image moved by {travel:?}"
    );

    // Wheel down: smaller again.
    cx.simulate_event(ScrollEvent {
        position: pointer,
        delta: ScrollDelta::Lines(point(0.0, -1.0)),
        ..ScrollEvent::default()
    });
    assert!(bounds(&mut cx, "image-preview").size.width < dragged.size.width);
}
