//! Layout checks for the top row of the agent dock (#713): on both sides, at every width and
//! zoom, with and without window buttons, its buttons stay inside the dock, next to each other,
//! and leave space that moves the window. The decision what fits is a sum of widths
//! (`dock_row.rs` in `creso-ui-chat`), so this also checks those sums against the real layout.
//!
//! These count no renders.

use creso_agents::ALL_PROVIDERS;
use creso_core::{MIN_AGENT_DOCK_WIDTH, SidebarPosition};
use creso_kit::{Bounds, Modifiers, Pixels, TestAppContext, VisualTestContext, WindowButton};

use super::super::fixture::{Harness, OpenFile};
use crate::actions::QuickOpen;
use crate::window_chrome::has_traffic_lights;
use crate::window_frame::ButtonGroup;

/// Slack for sub-pixel layout rounding when comparing edges.
const EPSILON: f32 = 0.5;

const NONE: ButtonGroup = [None, None, None];
const ALL: ButtonGroup = [
    Some(WindowButton::Minimize),
    Some(WindowButton::Maximize),
    Some(WindowButton::Close),
];

#[derive(Clone, Copy, Debug)]
struct Case {
    dock: SidebarPosition,
    width: f32,
    zoom: f32,
    providers: usize,
    /// Window buttons in the corner the dock holds.
    buttons: bool,
}

fn bounds(harness: &Harness, id: &'static str, cx: &TestAppContext) -> Option<Bounds<Pixels>> {
    VisualTestContext::from_window(harness.window, cx).debug_bounds(id)
}

fn redraw(harness: &Harness, cx: &TestAppContext) {
    let mut window_cx = VisualTestContext::from_window(harness.window, cx);
    window_cx.run_until_parked();
    window_cx.update(|window, _| window.refresh());
    window_cx.run_until_parked();
}

fn boot(scenario: &str, cx: &TestAppContext) -> Harness {
    Harness::boot_with(
        scenario,
        OpenFile::Main,
        |config| config.agent_dock_visible = true,
        cx,
    )
}

fn apply(harness: &Harness, case: Case, cx: &TestAppContext) {
    harness.update_workspace(cx, |workspace, window, cx| {
        workspace.config.sidebar_position = case.dock.opposite();
        workspace.config.set_agent_dock_width(case.width);
        let zoom = case.zoom - workspace.config.ui_scale;
        workspace.adjust_ui_scale(zoom, window, cx);
        workspace.with_chat(cx, |chat, cx| chat.sync_agent_panel_config(cx));
        workspace.chat().update_agent_state(cx, |agents| {
            for (index, provider) in ALL_PROVIDERS.into_iter().enumerate() {
                (agents.profiles).set_provider_enabled(provider, index < case.providers);
            }
        });
        let buttons = if case.buttons { ALL } else { NONE };
        let (left, right) = match case.dock {
            SidebarPosition::Left => (buttons, NONE),
            SidebarPosition::Right => (NONE, buttons),
        };
        let frame = workspace.status.window_frame.clone();
        frame.update(cx, |frame, cx| frame.set_buttons_for_test(left, right, cx));
        cx.notify();
    });
    redraw(harness, cx);
}

/// Checks one layout and returns whether the new-chat buttons and the actions are in the row.
fn check_row(harness: &Harness, case: Case, cx: &TestAppContext) -> (bool, bool) {
    let part = |id| {
        let found = bounds(harness, id, cx);
        assert!(found.is_some(), "{case:?}: no {id}");
        found.unwrap_or_default()
    };
    let row = part("agent-dock-row");
    let (new_chats, actions) = (part("new-chat-buttons"), part("agent-dock-actions"));
    let grab = part("agent-dock-grab");
    let context = format!("{case:?}: row {row:?}, new {new_chats:?}, actions {actions:?}");

    assert!(
        (f32::from(row.size.width) - case.width.mul_add(case.zoom, -1.0)).abs() < EPSILON,
        "the row does not reach the edges of the dock ({context})"
    );
    assert!(row.top() == Pixels::ZERO, "a strip is above ({context})");
    // 0.75 rem.
    assert!(
        f32::from(grab.size.width) >= 12.0_f32.mul_add(case.zoom, -EPSILON),
        "nothing left to grab ({grab:?}, {context})"
    );
    let mut in_row = vec![("grab", grab)];
    let mut has = |name, part: Bounds<Pixels>| {
        assert!(
            f32::from(row.left() - part.left()) < EPSILON
                && f32::from(part.right() - row.right()) < EPSILON,
            "{name} leaves the dock ({part:?}, {context})"
        );
        let inside = part.top() < row.bottom();
        if inside {
            assert!(
                part.top() >= row.top() && part.bottom() <= row.bottom(),
                "{name} is cut off ({part:?}, {context})"
            );
            in_row.push((name, part));
        }
        inside
    };
    let result = (has("new chats", new_chats), has("actions", actions));
    if !has_traffic_lights() {
        if case.dock == SidebarPosition::Left {
            assert!(has("menu", part("app-menu-button")), "{context}");
        }
        if case.buttons {
            for id in ["window-minimize", "window-maximize", "window-close"] {
                assert!(has(id, part(id)), "{id} is below the row ({context})");
            }
        }
    }
    in_row.sort_by(|(_, a), (_, b)| f32::from(a.left()).total_cmp(&f32::from(b.left())));
    for pair in in_row.windows(2) {
        if let [(first, a), (second, b)] = pair {
            assert!(
                f32::from(a.right() - b.left()) < EPSILON,
                "{first} covers {second} ({in_row:?}, {context})"
            );
        }
    }
    result
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn the_dock_row_fits_at_every_width_and_zoom(cx: &TestAppContext) {
    let harness = boot("the_dock_row_fits", cx);
    for dock in [SidebarPosition::Left, SidebarPosition::Right] {
        for zoom in [0.7, 0.8, 1.0, 1.5] {
            for width in [MIN_AGENT_DOCK_WIDTH, 320.0, 500.0] {
                for providers in [1, 4, ALL_PROVIDERS.len()] {
                    for buttons in [false, true] {
                        let case = Case {
                            dock,
                            width,
                            zoom,
                            providers,
                            buttons,
                        };
                        apply(&harness, case, cx);
                        let (new_chats, actions) = check_row(&harness, case, cx);
                        assert!(
                            actions || (buttons && zoom < 1.0),
                            "{case:?}: the actions wrapped"
                        );
                        if providers == 4 && width >= 320.0 && !buttons && !has_traffic_lights() {
                            assert!(new_chats, "{case:?}: the new-chat buttons wrapped");
                        }
                    }
                }
            }
        }
    }
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn the_buttons_above_a_modal_line_up_with_the_dock_row(cx: &mut TestAppContext) {
    if has_traffic_lights() {
        return;
    }
    let harness = boot("the_buttons_above_a_modal_line_up", cx);
    for dock in [SidebarPosition::Left, SidebarPosition::Right] {
        let case = Case {
            dock,
            width: 320.0,
            zoom: 1.0,
            providers: 4,
            buttons: true,
        };
        apply(&harness, case, cx);
        let below = bounds(&harness, "window-close", cx);
        assert!(below.is_some(), "{case:?}: no close button");
        cx.dispatch_action(harness.window, QuickOpen);
        redraw(&harness, cx);
        assert!(
            harness.read_workspace(cx, |workspace, _| workspace.modal.active.is_some()),
            "Quick Open did not open"
        );
        // The later one drawn, above the modal, is the one reported.
        assert_eq!(bounds(&harness, "window-close", cx), below, "{case:?}");
        harness.update_workspace(cx, |workspace, _, cx| {
            workspace.modal.active = None;
            cx.notify();
        });
        redraw(&harness, cx);
    }
}

/// A chat that may delegate shows the switch in all states, and a click turns it on.
#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn the_delegation_icon_toggles_the_chat(cx: &TestAppContext) {
    let harness = Harness::boot_with(
        "the_delegation_icon_toggles",
        OpenFile::Main,
        |config| {
            config.agent_dock_visible = true;
            config.agent_delegation.enabled = true;
            (config.agent_delegation.targets).push(
                creso_core::agent_delegation::DelegationTarget::new("codex", None),
            );
        },
        cx,
    );
    let mut added = false;
    harness.update_workspace(cx, |workspace, _, cx| {
        added =
            (workspace.agent_panel).update(cx, |panel, cx| panel.add_idle_chats_for_perf(1, cx));
    });
    assert!(added, "the agent dock has no project or provider");
    let enabled = |cx: &TestAppContext| {
        harness.read_workspace(cx, |workspace, cx| {
            (workspace.chat().active_agent_session_id(cx))
                .and_then(|id| workspace.chat().agent_session(id, cx))
                .map(|session| session.delegation.enabled)
        })
    };
    assert_eq!(enabled(cx), Some(false));
    for expected in [true, false] {
        redraw(&harness, cx);
        let switch = bounds(&harness, "chat-delegation-switch", cx);
        assert!(switch.is_some(), "no delegation switch");
        let switch = switch.unwrap_or_default();
        assert_eq!(switch.size.width, switch.size.height, "not just an icon");
        let mut window_cx = VisualTestContext::from_window(harness.window, cx);
        window_cx.simulate_click(switch.center(), Modifiers::default());
        window_cx.run_until_parked();
        assert_eq!(enabled(cx), Some(expected));
    }
}
