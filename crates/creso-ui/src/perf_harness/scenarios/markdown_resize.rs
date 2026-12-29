//! Exercise the real resize handle with a document much taller than the window.

use std::sync::atomic::Ordering;

use creso_core::SidebarPosition;
use creso_kit::{Modifiers, MouseButton, TestAppContext, VisualTestContext, point, px};

use super::super::fixture::{Harness, OpenFile};

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn resizing_beside_a_long_preview(cx: &TestAppContext) {
    let harness = Harness::boot_with(
        "markdown_resize",
        OpenFile::Main,
        |config| {
            config.sidebar_visible = true;
            config.sidebar_position = SidebarPosition::Left;
            config.sidebar_width = 250.0;
        },
        cx,
    );
    let source = "## Section\n\nSome **formatted** words that wrap when the sidebar gets wider. \
                  This paragraph spans several lines in a narrow pane.\n\n```\nexample\n```\n\n";
    harness.update_workspace(cx, |ws, window, cx| {
        ws.open_markdown_preview("Long preview", &source.repeat(200), window, cx);
    });
    let mut window = VisualTestContext::from_window(harness.window, cx);
    window.update(|window, _| window.refresh());
    window.run_until_parked();
    let handle = window.debug_bounds("sidebar-resize-handle");
    assert!(handle.is_some(), "missing sidebar handle");
    let start = handle.unwrap_or_default().center();
    let left = MouseButton::Left;
    let modifiers = Modifiers::default();
    window.simulate_mouse_down(start, left, modifiers);
    let built = harness.read_workspace(cx, |ws, _| {
        ws.markdown_previews
            .values()
            .next()
            .map(|preview| preview.code_blocks_built.clone())
    });
    assert!(built.is_some(), "missing preview");
    let built = built.unwrap_or_default();
    // Each section has one code block. Count actual builds, since a single
    // TextView render could still lay out all 200 sections.
    built.store(0, Ordering::Relaxed);
    for step in (1_u16..=10).chain((0..10).rev()) {
        let travel = f32::from(step) * 10.0;
        let position = point(start.x + px(travel), start.y);
        window.simulate_mouse_move(position, left, modifiers);
        let width = harness.read_workspace(cx, |ws, _| ws.config.sidebar_width);
        assert!((width - 250.0 - travel).abs() < 0.5);
        let count = built.swap(0, Ordering::Relaxed);
        assert!(
            (1..50).contains(&count),
            "built {count} code blocks at width {width}"
        );
    }
    window.simulate_mouse_up(start, left, modifiers);
}
