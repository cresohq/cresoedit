//! Dragging the Agent Dock's resize handle renders only the views whose size changes.
//!
//! A GPUI drag redrew the whole window on every mouse move, which rebuilt the sidebar, its
//! file tree, and the status bar too, though none of them changed.

use creso_core::SidebarPosition;
use creso_kit::{
    Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, TestAppContext,
    VisualTestContext, point, px,
};

use super::super::fixture::{Harness, OpenFile, check};
use super::STEPS;

/// Window pixels per mouse move: the 50 moves stay between the dock's minimum and maximum.
const MOVE: f32 = 4.0;

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn resizing_the_agent_dock(cx: &mut TestAppContext) {
    let harness = Harness::boot_with(
        "resizing_the_agent_dock",
        OpenFile::Main,
        |config| {
            config.agent_dock_visible = true;
            config.agent_dock_width = 320.0;
        },
        cx,
    );
    let mut window_cx = VisualTestContext::from_window(harness.window, cx);
    window_cx.update(|window, _| window.refresh());
    window_cx.run_until_parked();
    let handle = window_cx.debug_bounds("agent-dock-resize-handle");
    assert!(handle.is_some(), "the Agent Dock shows no resize handle");
    let start = handle.unwrap_or_default().center();
    let (before, on_left) = harness.read_workspace(cx, |workspace, _| {
        let config = &workspace.config;
        (
            config.agent_dock_width,
            config.agent_dock_position() == SidebarPosition::Left,
        )
    });
    // Away from the dock's edge, which widens it.
    let step = if on_left { px(MOVE) } else { px(-MOVE) };

    let counts = harness.measure(cx, |cx, window| {
        let mut window_cx = VisualTestContext::from_window(window, cx);
        window_cx.simulate_event(MouseDownEvent {
            position: start,
            button: MouseButton::Left,
            modifiers: Modifiers::default(),
            click_count: 1,
            first_mouse: false,
        });
        let mut position = start;
        for _ in 0..STEPS {
            position = point(position.x + step, start.y);
            window_cx.simulate_event(MouseMoveEvent {
                position,
                pressed_button: Some(MouseButton::Left),
                modifiers: Modifiers::default(),
            });
        }
        window_cx.simulate_event(MouseUpEvent {
            position,
            button: MouseButton::Left,
            modifiers: Modifiers::default(),
            click_count: 1,
        });
    });
    let after = harness.read_workspace(cx, |workspace, _| workspace.config.agent_dock_width);
    let scale = harness.read_workspace(cx, |workspace, _| workspace.config.ui_scale);
    #[expect(clippy::cast_precision_loss, reason = "STEPS is small")]
    let expected = before + MOVE * STEPS as f32 / scale;
    assert!(
        (after - expected).abs() < 0.5,
        "the dock is {after} wide, expected {expected}: {counts:?}"
    );
    check("resizing_the_agent_dock", &counts);
}
