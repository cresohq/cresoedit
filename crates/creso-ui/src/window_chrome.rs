//! Window options, the drag areas of the top rows, and what sits in the upper window corners.
//!
//! CresoEdit uses [`creso_kit::component::TitleBar::window_options`], which sets
//! `app_owns_titlebar_drag: true`. `AppKit` therefore never moves the window from the
//! titlebar region — the UI must call [`creso_kit::Window::start_window_move`] on
//! dedicated drag hit-targets (empty tab-bar space, the slot of the top-left corner, the top
//! strip of the sidebar, the top row of the agent dock).
//!
//! The bar that reaches the top-left corner starts with [`left_corner`]: room for the traffic
//! lights on macOS, the app menu button elsewhere. The bar that reaches the top-right corner
//! ends with [`right_corner`]: the window buttons, while the app draws the window frame.

mod drag;

use creso_core::SidebarPosition;
use creso_kit::assets::IconName as LucideIcon;
use creso_kit::component::tooltip::Tooltip;
use creso_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, TitleBar};
use creso_kit::{
    AbsoluteLength, App, Div, Entity, InteractiveElement as _, IntoElement, MouseButton,
    ParentElement as _, Role, StatefulInteractiveElement as _, Styled as _, WeakEntity, Window,
    WindowButton, WindowControlArea, WindowDecorations, WindowOptions, div,
    prelude::FluentBuilder as _, px, relative, rems,
};

use crate::window_frame::{ButtonGroup, FrameState, WindowFrame};
use crate::workspace::CresoWorkspace;
use drag::drag_area;

/// Application id of the windows on Linux: the Wayland `app_id` and the X11 `WM_CLASS`. It is
/// the name of `cresoedit.desktop`, which lets the desktop match windows to the launcher.
pub(crate) const LINUX_APP_ID: &str = "cresoedit";

/// Whether the window has macOS traffic lights in its top-left corner. Elsewhere that corner
/// holds the app menu button.
pub(crate) const fn has_traffic_lights() -> bool {
    cfg!(target_os = "macos")
}

/// The options every editor window starts from: no system title bar, the app moves the window
/// itself. Linux additionally asks for client-side decorations; a desktop that cannot provide
/// them answers with its own title bar, which the app then leaves alone.
pub(crate) fn base_window_options() -> WindowOptions {
    let mut options = TitleBar::window_options();
    if !cfg!(target_os = "macos") {
        options.window_decorations = Some(WindowDecorations::Client);
        options.app_id = Some(String::from(LINUX_APP_ID));
    }
    options
}

/// Horizontal inset reserved for macOS traffic lights in the editor tab bar.
pub(crate) const TRAFFIC_LIGHT_INSET: f32 = 76.0;

/// Height of the strip above the sidebar when it holds an upper window corner. The traffic lights
/// keep their size at any interface zoom, the menu button and the window buttons grow with it.
pub(crate) fn panel_strip_height() -> AbsoluteLength {
    if has_traffic_lights() {
        px(30.0).into()
    } else {
        rems(1.875).into()
    }
}

/// Width of one window button.
const WINDOW_BUTTON_WIDTH: f32 = 34.0;

/// Space before the window buttons that always moves the window, also when the tabs of a full
/// tab bar leave no other empty space.
const BUTTON_DRAG_GAP: f32 = 24.0;

/// Width of the slot around the app menu button: its icon, padding, and margins.
const MENU_SLOT_REMS: f32 = 1.875;

/// Width in pixels of what [`left_corner`] or [`right_corner`] draws for a bar that holds the
/// corner on `side`, at `rem` pixels per rem.
pub(crate) fn corner_width(side: SidebarPosition, frame: FrameState, rem: f32) -> f32 {
    let buttons = |group: ButtonGroup| {
        group
            .iter()
            .flatten()
            .map(|_| WINDOW_BUTTON_WIDTH)
            .sum::<f32>()
    };
    match side {
        SidebarPosition::Left if has_traffic_lights() => TRAFFIC_LIGHT_INSET,
        SidebarPosition::Left => MENU_SLOT_REMS.mul_add(rem, buttons(frame.left)),
        SidebarPosition::Right if has_traffic_lights() => 0.0,
        SidebarPosition::Right => match buttons(frame.right) {
            0.0 => 0.0,
            width => width + BUTTON_DRAG_GAP,
        },
    }
}

/// Empty flex stretch used inside tab / top bars as a window-drag hit-target.
pub(crate) fn window_drag_flex_fill(id: impl Into<creso_kit::ElementId>) -> impl IntoElement {
    drag_area(id, div().flex_1().h_full())
}

/// Lies above the title of the diff header and moves the window, like the empty space of a tab
/// bar. macOS moves the window from the room of the traffic lights only.
pub(crate) fn diff_title_drag() -> Option<impl IntoElement> {
    (!has_traffic_lights()).then(|| {
        drag_area(
            "diff-title-drag",
            div()
                .debug_selector(|| "diff-title-drag".into())
                .absolute()
                .inset_0(),
        )
    })
}

/// The start of a bar that reaches the top-left window corner, or `None` if it does not (`held`).
pub(crate) fn left_corner(held: bool, frame: &Entity<WindowFrame>, cx: &App) -> Option<Div> {
    if !held {
        return None;
    }
    let slot = div().flex().flex_row().h_full().flex_shrink_0();
    if has_traffic_lights() {
        return Some(slot.child(drag_area(
            "traffic-light-drag-spacer",
            div().w(px(TRAFFIC_LIGHT_INSET)).h_full().flex_shrink_0(),
        )));
    }
    let frame = frame.read(cx);
    let state = frame.state();
    Some(
        slot.items_center()
            .child(window_buttons(
                state.left,
                state.maximized,
                frame.workspace(),
                cx,
            ))
            .child(menu_button(cx).mx_1()),
    )
}

/// The end of a bar that reaches the top-right window corner (`held`): the window buttons, if the
/// app draws them.
///
/// In a bar too narrow for all of it, the close button is the last to go.
pub(crate) fn right_corner(held: bool, frame: &Entity<WindowFrame>, cx: &App) -> Option<Div> {
    if !held || has_traffic_lights() {
        return None;
    }
    let frame = frame.read(cx);
    let state = frame.state();
    state.right.first().copied().flatten()?;
    Some(
        div()
            .flex()
            .flex_row()
            .justify_end()
            .h_full()
            .flex_shrink_0()
            .max_w(relative(1.0))
            .overflow_hidden()
            .child(drag_area(
                "window-buttons-drag",
                div().w(px(BUTTON_DRAG_GAP)).h_full().flex_shrink_0(),
            ))
            .child(window_buttons(
                state.right,
                state.maximized,
                frame.workspace(),
                cx,
            )),
    )
}

/// The window buttons again, for the layer above a modal: its backdrop covers the top rows, and the
/// window can still be moved, minimized, maximized, and closed. `heights` are those of the rows at
/// the left and the right corner. `None` without buttons of the app.
pub(crate) fn buttons_above_modal(
    heights: (AbsoluteLength, AbsoluteLength),
    frame: &Entity<WindowFrame>,
    cx: &App,
) -> Option<Div> {
    let state = frame.read(cx).state();
    if !state.has_buttons() {
        return None;
    }
    let left = window_buttons(state.left, state.maximized, frame.read(cx).workspace(), cx);
    Some(
        div()
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .flex()
            .flex_row()
            .items_start()
            .justify_between()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .h(heights.0)
                    .occlude()
                    .child(left)
                    .when(state.left.iter().any(Option::is_some), |corner| {
                        corner.child(drag_area(
                            "window-buttons-drag-left",
                            div().w(px(BUTTON_DRAG_GAP)).h_full(),
                        ))
                    }),
            )
            .children(
                right_corner(true, frame, cx)
                    .map(|corner| div().h(heights.1).occlude().child(corner)),
            ),
    )
}

/// The strip above the sidebar on `side` when its top corner holds something: the traffic
/// lights or the menu button on the left, the window buttons on the right. Its empty space moves
/// the window.
pub(crate) fn panel_strip(
    id: &'static str,
    side: SidebarPosition,
    window_fullscreen: bool,
    frame: &Entity<WindowFrame>,
    cx: &App,
) -> Option<Div> {
    let strip = div()
        .flex()
        .flex_row()
        .flex_shrink_0()
        .h(panel_strip_height());
    match side {
        SidebarPosition::Left if has_traffic_lights() => {
            (!window_fullscreen).then(|| strip.child(window_drag_flex_fill(id)))
        }
        SidebarPosition::Left => left_corner(true, frame, cx).map(|corner| {
            strip
                // Up to the edge of the window, over the padding of the panel.
                .ml_neg_2p5()
                .child(corner)
                .child(window_drag_flex_fill(id))
        }),
        SidebarPosition::Right => right_corner(true, frame, cx).map(|corner| {
            strip
                .mr_neg_2p5()
                .child(window_drag_flex_fill(id))
                .child(corner)
        }),
    }
}

/// The button that opens the app menus where there is no system menu bar.
///
/// A plain element like the buttons of the status bar: a `Button` would add a focus stop.
fn menu_button(cx: &App) -> creso_kit::Stateful<Div> {
    let theme = cx.theme();
    let (hover_surface, hover_text) = (theme.secondary_hover, theme.foreground);
    div()
        .id("app-menu-button")
        .role(Role::Button)
        .aria_label(tr!("app.window_chrome.menu"))
        .debug_selector(|| "app-menu-button".into())
        .flex()
        .items_center()
        .justify_center()
        .p_1()
        .rounded_sm()
        .cursor_pointer()
        .text_color(theme.muted_foreground)
        .hover(move |style| style.bg(hover_surface).text_color(hover_text))
        .tooltip(|window, cx| Tooltip::new(tr!("app.window_chrome.menu")).build(window, cx))
        .on_mouse_down(MouseButton::Left, take_press)
        .on_click(|event, window, cx| {
            // At the pointer, or under the button when the keyboard opened them.
            cx.stop_propagation();
            crate::menu::compact_app_menu().show(event.position(), window, cx);
        })
        .child(Icon::new(LucideIcon::Menu).small())
}

/// Minimize, maximize or restore, and close, in the order of `buttons`.
fn window_buttons(
    buttons: ButtonGroup,
    maximized: bool,
    workspace: &WeakEntity<CresoWorkspace>,
    cx: &App,
) -> Div {
    div().flex().flex_row().h_full().flex_shrink_0().children(
        buttons
            .into_iter()
            .flatten()
            .map(|button| window_button(button, maximized, workspace.clone(), cx)),
    )
}

fn window_button(
    button: WindowButton,
    maximized: bool,
    workspace: WeakEntity<CresoWorkspace>,
    cx: &App,
) -> impl IntoElement {
    let theme = cx.theme();
    let (id, label, icon, area) = match button {
        WindowButton::Minimize => (
            "window-minimize",
            tr!("app.shared.minimize"),
            IconName::WindowMinimize,
            WindowControlArea::Min,
        ),
        WindowButton::Maximize if maximized => (
            "window-restore",
            tr!("app.window_chrome.restore"),
            IconName::WindowRestore,
            WindowControlArea::Max,
        ),
        WindowButton::Maximize => (
            "window-maximize",
            tr!("app.window_chrome.maximize"),
            IconName::WindowMaximize,
            WindowControlArea::Max,
        ),
        WindowButton::Close => (
            "window-close",
            tr!("common.close"),
            IconName::WindowClose,
            WindowControlArea::Close,
        ),
    };
    let (hover_bg, active_bg, hover_text) = if button == WindowButton::Close {
        (theme.danger, theme.danger_active, theme.danger_foreground)
    } else {
        (
            theme.secondary_hover,
            theme.secondary_active,
            theme.secondary_foreground,
        )
    };
    div()
        .id(id)
        .role(Role::Button)
        .aria_label(label)
        .debug_selector(|| id.into())
        .flex()
        .items_center()
        .justify_center()
        .w(px(WINDOW_BUTTON_WIDTH))
        .h_full()
        .flex_shrink_0()
        .text_color(theme.foreground)
        .hover(move |style| style.bg(hover_bg).text_color(hover_text))
        .active(move |style| style.bg(active_bg).text_color(hover_text))
        .map(|element| {
            if cfg!(windows) {
                // The system presses the button there.
                return element.window_control_area(area);
            }
            element
                .on_mouse_down(MouseButton::Left, take_press)
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    match button {
                        WindowButton::Minimize => window.minimize_window(),
                        WindowButton::Maximize => window.zoom_window(),
                        WindowButton::Close => close_window(&workspace, window, cx),
                    }
                })
        })
        .child(Icon::new(icon).small())
}

/// The same path as File → Close Window: ask about edits no backup covers, save the session,
/// then close.
fn close_window(workspace: &WeakEntity<CresoWorkspace>, window: &mut Window, cx: &mut App) {
    let close_now = workspace
        .update(cx, |workspace, cx| {
            workspace.request_window_close(window, cx)
        })
        .unwrap_or(true);
    if close_now {
        window.remove_window();
    }
}

/// Keeps the press of a button from the bar below it, which would move the window or take the
/// focus.
fn take_press(_: &creso_kit::MouseDownEvent, window: &mut Window, cx: &mut App) {
    window.prevent_default();
    cx.stop_propagation();
}
