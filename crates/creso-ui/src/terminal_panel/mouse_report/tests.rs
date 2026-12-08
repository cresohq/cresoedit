use super::*;

use gpui_kit::{NavigationDirection, point, px};

const CELL: TerminalCellPos = TerminalCellPos::new(1, 2);

#[test]
fn platform_buttons_map_to_program_buttons() {
    assert_eq!(
        terminal_button(MouseButton::Left),
        Some(TerminalMouseButton::Left)
    );
    assert_eq!(
        terminal_button(MouseButton::Middle),
        Some(TerminalMouseButton::Middle)
    );
    assert_eq!(
        terminal_button(MouseButton::Right),
        Some(TerminalMouseButton::Right)
    );
    assert_eq!(
        terminal_button(MouseButton::Navigate(NavigationDirection::Back)),
        None
    );
}

#[test]
fn shift_and_cmd_keep_the_mouse_local() {
    let none = Modifiers::default();
    assert!(!keeps_mouse_local(none));
    let ctrl_alt = Modifiers {
        control: true,
        alt: true,
        ..Modifiers::default()
    };
    assert!(!keeps_mouse_local(ctrl_alt));
    assert_eq!(
        mouse_modifiers(ctrl_alt),
        MouseModifiers {
            shift: false,
            alt: true,
            control: true
        }
    );
    assert!(keeps_mouse_local(Modifiers {
        shift: true,
        ..Modifiers::default()
    }));
    assert!(keeps_mouse_local(Modifiers {
        platform: true,
        ..Modifiers::default()
    }));
}

#[test]
fn wheel_lines_use_the_scrollback_pixel_scale() {
    assert!((wheel_lines(&ScrollDelta::Lines(point(0.0, -2.0))) + 2.0).abs() < f32::EPSILON);
    let pixels = ScrollDelta::Pixels(point(px(0.0), px(SCROLL_PIXELS_PER_LINE * 3.0)));
    assert!((wheel_lines(&pixels) - 3.0).abs() < 1e-4);
}

#[test]
fn wheel_steps_collect_fractions_and_reset_on_direction_change() {
    let mut wheel = WheelSteps::default();
    assert_eq!(wheel.push(0.4), 0);
    assert_eq!(wheel.push(0.4), 0);
    assert_eq!(wheel.push(0.4), 1);
    assert_eq!(wheel.push(2.0), 2);
    // Turning around drops the leftover upward fraction.
    assert_eq!(wheel.push(-0.9), 0);
    assert_eq!(wheel.push(-0.2), -1);
    assert_eq!(wheel.push(0.0), 0);
    assert_eq!(wheel.push(f32::NAN), 0);
    assert_eq!(wheel.push(1_000.0), 64);
    assert_eq!(wheel.push(-1_000.0), -64);
}

#[test]
fn releases_only_count_for_presses_sent_to_the_program() {
    let mut report = MouseReport::default();
    assert!(!report.release(TerminalMouseButton::Left));
    report.press(TerminalMouseButton::Left, CELL);
    assert_eq!(report.drag_button(), Some(TerminalMouseButton::Left));
    assert!(report.release(TerminalMouseButton::Left));
    assert!(!report.release(TerminalMouseButton::Left));
    assert_eq!(report.drag_button(), None);
}

#[test]
fn drags_report_the_latest_held_button() {
    let mut report = MouseReport::default();
    report.press(TerminalMouseButton::Left, CELL);
    report.press(TerminalMouseButton::Right, CELL);
    assert_eq!(report.drag_button(), Some(TerminalMouseButton::Right));
    assert!(report.release(TerminalMouseButton::Right));
    assert_eq!(report.drag_button(), Some(TerminalMouseButton::Left));
    report.release_all();
    assert_eq!(report.drag_button(), None);
    assert!(!report.release(TerminalMouseButton::Left));
}

#[test]
fn wheel_presses_are_not_held() {
    let mut report = MouseReport::default();
    report.press(TerminalMouseButton::WheelUp, CELL);
    assert_eq!(report.drag_button(), None);
    assert!(!report.release(TerminalMouseButton::WheelUp));
}

#[test]
fn moves_inside_one_cell_send_nothing() {
    let mut report = MouseReport::default();
    assert!(report.move_to(CELL));
    assert!(!report.move_to(CELL));
    assert!(report.move_to(TerminalCellPos::new(1, 3)));
    report.press(TerminalMouseButton::Left, TerminalCellPos::new(4, 4));
    assert!(!report.move_to(TerminalCellPos::new(4, 4)));
}
