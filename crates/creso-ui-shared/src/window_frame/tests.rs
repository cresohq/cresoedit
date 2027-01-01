use creso_core::SidebarPosition;
use creso_kit::{Decorations, Tiling, WindowButton, WindowControls};

use super::{
    CornerRows, DEFAULT_BUTTONS, FrameState, HeldCorners, TopRow, app_draws_buttons,
    supported_buttons,
};

#[test]
fn panels_hold_the_corner_on_their_side() {
    use SidebarPosition::{Left, Right};
    use TopRow::{Center, Dock, Sidebar};
    let cases = [
        (None, None, Center, Center),
        (Some(Left), None, Sidebar, Center),
        (Some(Right), None, Center, Sidebar),
        (Some(Left), Some(Right), Sidebar, Dock),
        (Some(Right), Some(Left), Dock, Sidebar),
        (None, Some(Right), Center, Dock),
        (None, Some(Left), Dock, Center),
    ];
    for (index, (sidebar, dock, left, right)) in cases.into_iter().enumerate() {
        let rows = CornerRows::of(sidebar, dock);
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
