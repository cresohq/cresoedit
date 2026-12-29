use creso_core::{AppConfig, SidebarPosition};
use creso_kit::{Decorations, Tiling, WindowButton, WindowControls};

use super::{
    CornerRows, DEFAULT_BUTTONS, FrameState, HeldCorners, TopRow, app_draws_buttons,
    supported_buttons,
};

fn rows(sidebar: Option<SidebarPosition>, dock: bool, agent_fullscreen: bool) -> CornerRows {
    let config = AppConfig {
        sidebar_visible: sidebar.is_some(),
        sidebar_position: sidebar.unwrap_or(SidebarPosition::Left),
        agent_dock_visible: dock,
        ..AppConfig::default()
    };
    CornerRows::of(&config, agent_fullscreen)
}

#[test]
fn panels_hold_the_corner_on_their_side() {
    use SidebarPosition::{Left, Right};
    use TopRow::{Center, Dock, Sidebar};
    let cases = [
        (rows(None, false, false), Center, Center),
        (rows(Some(Left), false, false), Sidebar, Center),
        (rows(Some(Right), false, false), Center, Sidebar),
        // The dock is always opposite the sidebar, also while the sidebar is hidden.
        (rows(Some(Left), true, false), Sidebar, Dock),
        (rows(Some(Right), true, false), Dock, Sidebar),
        (rows(None, true, false), Center, Dock),
        // The agent panel in the center area replaces the dock.
        (rows(Some(Left), true, true), Sidebar, Center),
        (rows(Some(Right), true, true), Center, Sidebar),
        (rows(None, true, true), Center, Center),
    ];
    for (index, (rows, left, right)) in cases.into_iter().enumerate() {
        assert_eq!(rows, CornerRows { left, right }, "case {index}");
        assert_eq!(
            rows.center(),
            HeldCorners {
                left: left == Center,
                right: right == Center,
            },
            "case {index}"
        );
    }
}

#[test]
fn the_app_draws_buttons_only_on_a_frame_of_its_own() {
    let floating = Decorations::Client {
        tiling: Tiling::default(),
    };
    let tiled = Decorations::Client {
        tiling: Tiling::tiled(),
    };
    let snapped = Decorations::Client {
        tiling: Tiling {
            right: false,
            ..Tiling::tiled()
        },
    };
    assert!(app_draws_buttons(floating, false, false));
    assert!(
        app_draws_buttons(snapped, false, false),
        "snapped to a half"
    );
    assert!(app_draws_buttons(tiled, true, false), "maximized");
    assert!(!app_draws_buttons(tiled, false, false), "tiling manager");
    assert!(!app_draws_buttons(tiled, false, true), "fullscreen");
    assert!(
        !app_draws_buttons(tiled, true, true),
        "fullscreen over maximized"
    );
    assert!(!app_draws_buttons(Decorations::Server, false, false));
    assert!(!app_draws_buttons(Decorations::Server, true, false));
}

#[test]
fn unsupported_buttons_leave_no_gap() {
    let supported = WindowControls {
        maximize: false,
        ..WindowControls::default()
    };
    assert_eq!(
        supported_buttons(DEFAULT_BUTTONS, supported),
        [
            Some(WindowButton::Minimize),
            Some(WindowButton::Close),
            None
        ]
    );
    assert_eq!(
        supported_buttons(DEFAULT_BUTTONS, WindowControls::default()),
        DEFAULT_BUTTONS
    );
}

#[test]
fn a_frame_has_buttons_on_either_side() {
    assert!(!FrameState::default().has_buttons());
    let state = FrameState {
        left: [Some(WindowButton::Close), None, None],
        ..FrameState::default()
    };
    assert!(state.has_buttons());
}
