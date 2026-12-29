//! Layout checks for the upper window corners without a title bar (#646): the app menu button is
//! always at the top left, and the window buttons are at the top right while the app draws the
//! window frame, whichever bar reaches the corner.
//!
//! These count no renders. macOS has neither button.

use creso_core::SidebarPosition;
use creso_kit::{
    Bounds, Decorations, Modifiers, Pixels, TestAppContext, Tiling, VisualTestContext,
};

use super::super::fixture::{Harness, OpenFile};
use crate::actions::QuickOpen;

/// Shadow and border around the content of a floating window with client-side decorations.
const FRAME: f32 = 21.0;

/// The tallest top row, the diff header.
const ROW: f32 = 36.0;

const BUTTONS: [&str; 3] = ["window-minimize", "window-maximize", "window-close"];

const FLOATING: Decorations = Decorations::Client {
    tiling: Tiling {
        top: false,
        left: false,
        right: false,
        bottom: false,
    },
};

const TILED: Decorations = Decorations::Client {
    tiling: Tiling {
        top: true,
        left: true,
        right: true,
        bottom: true,
    },
};

/// A way to lay out the window, named for the failure message.
struct Layout {
    name: &'static str,
    sidebar: Option<SidebarPosition>,
    dock: bool,
    agent_fullscreen: bool,
}

const LAYOUTS: [Layout; 7] = [
    Layout {
        name: "editor only",
        sidebar: None,
        dock: false,
        agent_fullscreen: false,
    },
    Layout {
        name: "sidebar left",
        sidebar: Some(SidebarPosition::Left),
        dock: false,
        agent_fullscreen: false,
    },
    Layout {
        name: "sidebar right",
        sidebar: Some(SidebarPosition::Right),
        dock: false,
        agent_fullscreen: false,
    },
    Layout {
        name: "sidebar left, dock right",
        sidebar: Some(SidebarPosition::Left),
        dock: true,
        agent_fullscreen: false,
    },
    Layout {
        name: "dock left, sidebar right",
        sidebar: Some(SidebarPosition::Right),
        dock: true,
        agent_fullscreen: false,
    },
    Layout {
        name: "agent panel only",
        sidebar: None,
        dock: true,
        agent_fullscreen: true,
    },
    Layout {
        name: "agent panel, sidebar right",
        sidebar: Some(SidebarPosition::Right),
        dock: true,
        agent_fullscreen: true,
    },
];

fn decorate(harness: &Harness, decorations: Decorations, cx: &TestAppContext) {
    cx.simulate_window_decorations_change(harness.window, decorations);
    redraw(harness, cx);
}

fn redraw(harness: &Harness, cx: &TestAppContext) {
    let mut window_cx = VisualTestContext::from_window(harness.window, cx);
    window_cx.run_until_parked();
    window_cx.update(|window, _| window.refresh());
    window_cx.run_until_parked();
}

fn bounds(harness: &Harness, id: &'static str, cx: &TestAppContext) -> Option<Bounds<Pixels>> {
    VisualTestContext::from_window(harness.window, cx).debug_bounds(id)
}

fn window_width(harness: &Harness, cx: &TestAppContext) -> f32 {
    harness.read_window(cx, |_, window, _| f32::from(window.viewport_size().width))
}

/// The menu button is in the top-left corner, `inset` away from the edges of the window.
fn assert_menu(harness: &Harness, inset: f32, layout: &str, cx: &TestAppContext) {
    let menu = bounds(harness, "app-menu-button", cx);
    assert!(menu.is_some(), "{layout}: no menu button");
    let menu = menu.unwrap_or_default();
    assert!(
        f32::from(menu.left()) >= inset
            && f32::from(menu.left()) <= inset + 8.0
            && f32::from(menu.top()) >= inset
            && f32::from(menu.bottom()) <= inset + ROW,
        "{layout}: the menu button is not in the corner ({menu:?})"
    );
}

/// The window buttons end at the right edge of the window, `inset` away from it.
fn assert_buttons(harness: &Harness, inset: f32, layout: &str, cx: &TestAppContext) {
    let edge = window_width(harness, cx) - inset;
    let found: Vec<Bounds<Pixels>> = BUTTONS
        .iter()
        .filter_map(|id| bounds(harness, id, cx))
        .collect();
    assert_eq!(found.len(), BUTTONS.len(), "{layout}: {found:?}");
    let mut right = edge;
    for button in found.iter().rev() {
        assert!(
            (f32::from(button.right()) - right).abs() < 1.5,
            "{layout}: a button does not end at {right} ({found:?})"
        );
        assert!(
            f32::from(button.top()) <= inset + 1.0
                && f32::from(button.size.height) > 20.0
                && f32::from(button.bottom()) <= inset + ROW,
            "{layout}: a button is not in the top row ({found:?})"
        );
        right = f32::from(button.left());
    }
}

fn assert_no_buttons(harness: &Harness, layout: &str, cx: &TestAppContext) {
    for id in BUTTONS {
        assert_eq!(bounds(harness, id, cx), None, "{layout}: {id} is drawn");
    }
}

fn apply(harness: &Harness, layout: &Layout, cx: &TestAppContext) {
    harness.update_workspace(cx, |workspace, _, cx| {
        workspace.config.sidebar_visible = layout.sidebar.is_some();
        workspace.config.sidebar_position = layout.sidebar.unwrap_or(SidebarPosition::Left);
        workspace.config.agent_dock_visible = layout.dock;
        workspace.agent_fullscreen_open = layout.agent_fullscreen;
        workspace.with_chat(cx, |chat, cx| chat.sync_agent_panel_config(cx));
        cx.notify();
    });
    redraw(harness, cx);
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn the_corners_hold_the_menu_and_the_window_buttons(cx: &TestAppContext) {
    let harness = Harness::boot("the_corners_hold_the_menu", OpenFile::Main, cx);
    for layout in &LAYOUTS {
        apply(&harness, layout, cx);
        // Windows has no frame of the system, so the app always draws the buttons there.
        if cfg!(target_os = "linux") {
            decorate(&harness, Decorations::Server, cx);
            assert_menu(&harness, 0.0, layout.name, cx);
            assert_no_buttons(&harness, layout.name, cx);
            decorate(&harness, TILED, cx);
            assert_menu(&harness, 0.0, layout.name, cx);
            assert_no_buttons(&harness, layout.name, cx);
            decorate(&harness, FLOATING, cx);
            assert_menu(&harness, FRAME, layout.name, cx);
            assert_buttons(&harness, FRAME, layout.name, cx);
        } else {
            assert_menu(&harness, 0.0, layout.name, cx);
            assert_buttons(&harness, 0.0, layout.name, cx);
        }
    }
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn the_unsaved_banner_and_a_large_zoom_keep_the_corners(cx: &TestAppContext) {
    let harness = Harness::boot("the_unsaved_banner_keeps_the_corners", OpenFile::Main, cx);
    apply(&harness, &LAYOUTS[0], cx);
    let inset = if cfg!(target_os = "linux") {
        decorate(&harness, FLOATING, cx);
        FRAME
    } else {
        0.0
    };
    harness.update_workspace(cx, |workspace, _, cx| {
        workspace.modal.pending_close = workspace.active_focused_doc_id();
        cx.notify();
    });
    redraw(&harness, cx);
    assert_menu(&harness, inset, "banner", cx);
    assert_buttons(&harness, inset, "banner", cx);

    // The strip above a panel grows with the menu button.
    harness.update_workspace(cx, |workspace, window, _| {
        workspace.modal.pending_close = None;
        window.set_rem_size(creso_kit::px(32.0));
    });
    apply(&harness, &LAYOUTS[1], cx);
    let menu = bounds(&harness, "app-menu-button", cx).unwrap_or_default();
    assert!(
        f32::from(menu.top()) >= inset && f32::from(menu.bottom()) <= inset + 60.0,
        "the menu button leaves the strip at 200 % ({menu:?})"
    );
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn a_narrow_pane_keeps_the_close_button(cx: &TestAppContext) {
    let harness = Harness::boot("a_narrow_pane_keeps_close", OpenFile::MainAndLong, cx);
    apply(&harness, &LAYOUTS[0], cx);
    if cfg!(target_os = "linux") {
        decorate(&harness, FLOATING, cx);
    }
    harness.update_workspace(cx, |workspace, window, cx| {
        workspace.toggle_split_editor(window, cx);
    });
    VisualTestContext::from_window(harness.window, cx)
        .simulate_resize(creso_kit::size(creso_kit::px(260.0), creso_kit::px(500.0)));
    redraw(&harness, cx);
    let edge = window_width(&harness, cx);
    let close = bounds(&harness, "window-close", cx);
    assert!(close.is_some(), "no close button");
    let close = close.unwrap_or_default();
    assert!(
        f32::from(close.right()) <= edge && f32::from(close.right()) >= edge - FRAME - 1.0,
        "the close button is outside a {edge} px wide window ({close:?})"
    );
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn split_panes_share_the_corners(cx: &TestAppContext) {
    let harness = Harness::boot("split_panes_share_the_corners", OpenFile::MainAndLong, cx);
    apply(&harness, &LAYOUTS[0], cx);
    let inset = if cfg!(target_os = "linux") {
        decorate(&harness, FLOATING, cx);
        FRAME
    } else {
        0.0
    };
    harness.update_workspace(cx, |workspace, window, cx| {
        workspace.toggle_split_editor(window, cx);
    });
    redraw(&harness, cx);
    assert_eq!(
        harness.read_workspace(cx, |workspace, _| workspace.layout.pane_count()),
        2,
        "the editor did not split"
    );
    assert_menu(&harness, inset, "split", cx);
    assert_buttons(&harness, inset, "split", cx);
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn the_window_closes_while_a_modal_is_open(cx: &mut TestAppContext) {
    let harness = Harness::boot("the_window_closes_while_a_modal", OpenFile::Main, cx);
    let inset = if cfg!(target_os = "linux") {
        decorate(&harness, FLOATING, cx);
        FRAME
    } else {
        0.0
    };
    cx.dispatch_action(harness.window, QuickOpen);
    redraw(&harness, cx);
    assert!(
        harness.read_workspace(cx, |workspace, _| workspace.modal.active.is_some()),
        "Quick Open did not open"
    );
    assert_buttons(&harness, inset, "modal", cx);
    // Windows presses the button itself.
    if cfg!(target_os = "linux") {
        let close = bounds(&harness, "window-close", cx).unwrap_or_default();
        let mut window_cx = VisualTestContext::from_window(harness.window, cx);
        window_cx.simulate_click(close.center(), Modifiers::default());
        window_cx.run_until_parked();
        let open = cx.update(|cx| cx.windows().contains(&harness.window));
        assert!(!open, "the close button did not close the window");
    }
}
