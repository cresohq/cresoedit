//! What surrounds the content of a window: which top row holds its upper corners, and whether
//! the app draws the window buttons there.
//!
//! There is no title bar. On macOS the system draws the traffic lights over the top-left
//! corner; elsewhere that corner holds the app menu button, and the window buttons sit in the
//! top-right corner while the app draws the window frame itself ([`crate::window_chrome`]).

use std::rc::Rc;

use creso_core::{AppConfig, SidebarPosition};
use creso_kit::{
    App, AppContext as _, Context, Decorations, Entity, MAX_BUTTONS_PER_SIDE, Pixels, Point,
    Subscription, Window, WindowButton, WindowControls,
};

/// The window buttons at one end of the top rows, outermost order as the system wants it.
pub type ButtonGroup = [Option<WindowButton>; MAX_BUTTONS_PER_SIDE];

/// The top row that reaches an upper corner of the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TopRow {
    /// The strip above the sidebar.
    Sidebar,
    /// The row of the agent dock.
    Dock,
    /// The bar above the center area: the editor tabs, the diff header, or the agent bar.
    Center,
}

/// Which upper corners of the window a bar holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HeldCorners {
    pub left: bool,
    pub right: bool,
}

/// The top rows at the two upper corners.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CornerRows {
    pub left: TopRow,
    pub right: TopRow,
}

impl CornerRows {
    /// The rows of a window that shows its side panels as `config` says. The agent dock is
    /// hidden while the agent panel fills the center area.
    pub fn of(config: &AppConfig, agent_fullscreen: bool) -> Self {
        let sidebar = config.sidebar_visible.then_some(config.sidebar_position);
        let dock =
            (config.agent_dock_visible && !agent_fullscreen).then(|| config.agent_dock_position());
        let row = |side: SidebarPosition| {
            if sidebar == Some(side) {
                TopRow::Sidebar
            } else if dock == Some(side) {
                TopRow::Dock
            } else {
                TopRow::Center
            }
        };
        Self {
            left: row(SidebarPosition::Left),
            right: row(SidebarPosition::Right),
        }
    }

    /// The corners the bar above the center area holds.
    pub fn center(self) -> HeldCorners {
        HeldCorners {
            left: self.left == TopRow::Center,
            right: self.right == TopRow::Center,
        }
    }
}

/// The state of the window frame the top rows show. Compared on every move or resize, so a bar
/// is only redrawn when one of these changes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FrameState {
    pub maximized: bool,
    /// Window buttons in the top-left corner (some Linux desktops).
    pub left: ButtonGroup,
    /// Window buttons in the top-right corner.
    pub right: ButtonGroup,
}

impl FrameState {
    fn read(window: &Window, cx: &App) -> Self {
        let maximized = window.is_maximized();
        // The app hides the system title bar on Windows, so it always draws the buttons there.
        let decorations = if cfg!(windows) {
            Decorations::Client {
                tiling: creso_kit::Tiling::default(),
            }
        } else {
            window.window_decorations()
        };
        if !app_draws_buttons(decorations, maximized, window.is_fullscreen()) {
            return Self {
                maximized,
                ..Self::default()
            };
        }
        let (left, right) = cx
            .button_layout()
            .map_or(([None; MAX_BUTTONS_PER_SIDE], DEFAULT_BUTTONS), |layout| {
                (layout.left, layout.right)
            });
        let supported = window.window_controls();
        Self {
            maximized,
            left: supported_buttons(left, supported),
            right: supported_buttons(right, supported),
        }
    }

    /// Whether any window button is drawn by the app.
    pub fn has_buttons(self) -> bool {
        self.left.iter().chain(&self.right).any(Option::is_some)
    }
}

/// The buttons of a desktop that does not say otherwise.
const DEFAULT_BUTTONS: ButtonGroup = [
    Some(WindowButton::Minimize),
    Some(WindowButton::Maximize),
    Some(WindowButton::Close),
];

/// Whether the app draws the window buttons: only when it draws the window frame, and not in a
/// fullscreen window or one that a tiling window manager laid out. Those report all four edges as
/// tiled, as maximized windows do; a window snapped to one half keeps its buttons.
const fn app_draws_buttons(decorations: Decorations, maximized: bool, fullscreen: bool) -> bool {
    match decorations {
        Decorations::Server => false,
        Decorations::Client { tiling } => {
            let tiled = tiling.top && tiling.left && tiling.right && tiling.bottom;
            !fullscreen && (maximized || !tiled)
        }
    }
}

/// The buttons of `group` the window manager can honor, without gaps.
fn supported_buttons(group: ButtonGroup, supported: WindowControls) -> ButtonGroup {
    let mut kept = group.into_iter().flatten().filter(|button| match button {
        WindowButton::Minimize => supported.minimize,
        WindowButton::Maximize => supported.maximize,
        WindowButton::Close => true,
    });
    std::array::from_fn(|_| kept.next())
}

/// Something the window does when it is asked to.
type WindowCallback = Box<dyn Fn(&mut Window, &mut App)>;

/// What the buttons in the upper corners do that only the app knows.
pub struct FrameActions {
    /// Closes the window as File → Close Window does.
    pub close: WindowCallback,
    /// Opens the app menus at a position.
    pub show_menu: fn(Point<Pixels>, &mut Window, &mut App),
}

impl std::fmt::Debug for FrameActions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FrameActions").finish_non_exhaustive()
    }
}

/// Tells the bars at the upper corners about the window frame. It is notified only when the
/// [`FrameState`] changes, and only a bar that holds a corner reads it.
#[derive(Debug)]
pub struct WindowFrame {
    state: FrameState,
    actions: Rc<FrameActions>,
    _subscriptions: Vec<Subscription>,
}

impl WindowFrame {
    /// The frame of `window`. On macOS the system draws the window buttons, so nothing is
    /// observed there. `title` is the window title until the workspace sets one: Linux and Windows
    /// show it in the task switcher and the taskbar.
    pub fn create(
        title: &str,
        actions: FrameActions,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<Self> {
        if !cfg!(target_os = "macos") {
            window.set_window_title(title);
        }
        let actions = Rc::new(actions);
        cx.new(|cx| {
            if cfg!(target_os = "macos") {
                return Self {
                    state: FrameState::default(),
                    actions,
                    _subscriptions: Vec::new(),
                };
            }
            Self {
                state: FrameState::read(window, cx),
                actions,
                _subscriptions: vec![
                    cx.observe_window_bounds(window, Self::sync),
                    // Also reports a change between client- and server-side decorations.
                    cx.observe_window_appearance(window, Self::sync),
                    cx.observe_button_layout_changed(window, Self::sync),
                ],
            }
        })
    }

    fn sync(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let state = FrameState::read(window, cx);
        if self.state != state {
            self.state = state;
            cx.notify();
        }
    }

    /// Puts window buttons where the desktop of the test does not.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_buttons_for_test(
        &mut self,
        left: ButtonGroup,
        right: ButtonGroup,
        cx: &mut Context<'_, Self>,
    ) {
        self.state.left = left;
        self.state.right = right;
        cx.notify();
    }

    pub const fn state(&self) -> FrameState {
        self.state
    }

    pub const fn actions(&self) -> &Rc<FrameActions> {
        &self.actions
    }
}

#[cfg(test)]
mod tests;
