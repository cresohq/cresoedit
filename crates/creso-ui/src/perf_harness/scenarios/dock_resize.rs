//! Dragging the Agent Dock's resize handle renders only the views whose size changes.
//!
//! A GPUI drag redrew the whole window on every mouse move, which rebuilt the sidebar, its
//! file tree, and the status bar too, though none of them changed.

use creso_core::SidebarPosition;
use creso_kit::{
    Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, TestAppContext,
    VisualTestContext, point, px,
};

use super::super::fixture::{Harness, OpenFile};

// The dock's render counts are not recorded in perf-baseline-linux.json yet.
#[cfg(not(target_os = "linux"))]
#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn resizing_the_agent_dock(cx: &mut TestAppContext) {
    use super::super::fixture::check;
    use super::STEPS;

    const MOVE: f32 = 4.0;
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
        drag(&mut window_cx, start, step, STEPS);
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

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn resize_right_chat_list_with_terminal(cx: &mut TestAppContext) {
    let harness = Harness::boot_with(
        "right_chat_list",
        OpenFile::Main,
        |config| {
            config.sidebar_position = SidebarPosition::Left;
            config.sidebar_visible = true;
        },
        cx,
    );
    cx.dispatch_action(harness.window, crate::actions::ToggleAgentFullscreen);
    cx.run_until_parked();
    cx.dispatch_action(harness.window, crate::actions::ToggleTerminal);
    let mut view = VisualTestContext::from_window(harness.window, cx);
    view.update(|window, _| window.refresh());
    view.run_until_parked();
    let bounds = |view: &mut VisualTestContext, id| {
        let rect = view.debug_bounds(id);
        assert!(rect.is_some(), "missing {id}");
        rect.unwrap_or_default()
    };
    let handle = bounds(&mut view, "chat-rail-resize-handle");
    let terminal = bounds(&mut view, "terminal-resize-handle");
    assert!(terminal.right() <= handle.left());
    assert!(handle.right() <= bounds(&mut view, "ai-full-rail-archive").left());
    drag(&mut view, handle.center(), px(-32.0), 1);
    view.run_until_parked();
    let narrower = bounds(&mut view, "terminal-resize-handle");
    assert!((f32::from(terminal.size.width - narrower.size.width) - 32.0).abs() < 1.0);
}

fn drag(
    window_cx: &mut VisualTestContext,
    start: creso_kit::Point<creso_kit::Pixels>,
    step: creso_kit::Pixels,
    steps: usize,
) {
    window_cx.simulate_event(MouseDownEvent {
        position: start,
        button: MouseButton::Left,
        modifiers: Modifiers::default(),
        click_count: 1,
        first_mouse: false,
    });
    let mut position = start;
    for _ in 0..steps {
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
}
