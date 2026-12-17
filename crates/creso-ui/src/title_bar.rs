//! The window's own title bar on platforms without a global menu bar and traffic lights (Linux):
//! a compact menu button for the app menus, the window title, and the window buttons.
//!
//! The bar is a view of its own, so the workspace reuses it between frames. It is redrawn only
//! when the title or the state of the window frame changes. macOS keeps the system menu bar and
//! its traffic lights, so the view is never created there.
//!
//! When the desktop does not support client-side decorations, it draws its own title bar with
//! the title and the window buttons. This bar then only keeps the menu button.

use gpui_kit::assets::IconName as LucideIcon;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, TitleBar};
use gpui_kit::{
    App, AppContext as _, ClickEvent, Context, Decorations, Entity, InteractiveElement as _,
    IntoElement, MouseButton, ParentElement as _, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, WeakEntity, Window, div, px, rems,
};

use crate::workspace::CresoWorkspace;

/// Height of the bar in rems (30 px at 100% UI zoom), a little taller than a tab bar.
pub(crate) const TITLE_BAR_REMS: f32 = 1.875;

/// Whether windows on this platform draw the bar: everywhere but macOS, which keeps the system
/// menu bar and the traffic lights.
pub(crate) const fn is_shown() -> bool {
    !cfg!(target_os = "macos")
}

/// Distance in rems from the top of the window to the area that modal backdrops may cover. The
/// bar stays above them, so its window buttons, drag area, and menu keep working while a modal
/// is open and a click there never counts as a click on the backdrop.
pub(crate) const fn modal_top_inset_rems() -> f32 {
    if is_shown() { TITLE_BAR_REMS } else { 0.0 }
}

/// What the bar shows of the window frame. Compared on every move or resize, so the bar is
/// only redrawn when one of these changes.
#[derive(Clone, Copy, PartialEq, Eq)]
struct FrameState {
    decorations: Decorations,
    maximized: bool,
    fullscreen: bool,
}

impl FrameState {
    fn read(window: &Window) -> Self {
        Self {
            decorations: window.window_decorations(),
            maximized: window.is_maximized(),
            fullscreen: window.is_fullscreen(),
        }
    }
}

/// Whether the bar shows the window title itself. Under server-side decorations the system's
/// title bar already shows it.
const fn shows_title(decorations: Decorations) -> bool {
    matches!(decorations, Decorations::Client { .. })
}

pub(crate) struct WindowTitleBar {
    workspace: WeakEntity<CresoWorkspace>,
    title: SharedString,
    frame: FrameState,
    _subscriptions: [Subscription; 3],
}

impl WindowTitleBar {
    /// The bar for a window of this platform, or `None` where the system provides the title bar
    /// and the menus (macOS).
    ///
    /// `title` is the window title until the workspace sets one. The system gets it too, for
    /// the task switcher.
    pub(crate) fn create(
        title: &str,
        window: &mut Window,
        cx: &mut Context<'_, CresoWorkspace>,
    ) -> Option<Entity<Self>> {
        if !is_shown() {
            return None;
        }
        window.set_window_title(title);
        let workspace = cx.weak_entity();
        Some(cx.new(|cx| Self {
            workspace,
            title: SharedString::from(title.to_owned()),
            frame: FrameState::read(window),
            _subscriptions: [
                cx.observe_window_bounds(window, Self::sync_frame),
                cx.observe_window_appearance(window, Self::sync_frame),
                cx.observe_button_layout_changed(window, |_, _, cx| cx.notify()),
            ],
        }))
    }

    fn sync_frame(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let frame = FrameState::read(window);
        if self.frame != frame {
            self.frame = frame;
            cx.notify();
        }
    }

    /// Shows `title`, the same text the system gets as the window title.
    pub(crate) fn set_title(&mut self, title: &str, cx: &mut Context<'_, Self>) {
        if self.title.as_ref() != title {
            self.title = SharedString::from(title.to_owned());
            cx.notify();
        }
    }

    /// Opens the app menus at the pointer, or under the button when the keyboard opened them.
    fn open_menu(event: &ClickEvent, window: &mut Window, cx: &mut App) {
        crate::menu::compact_app_menu().show(event.position(), window, cx);
    }
}

impl Render for WindowTitleBar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        render_span!("title_bar");
        // Decorations can change between two notifications; the bar always draws the real state.
        let decorations = window.window_decorations();
        let muted = cx.theme().muted_foreground;
        let workspace = self.workspace.clone();
        let theme = cx.theme();
        let (hover_surface, hover_text) = (theme.secondary_hover, theme.foreground);
        // A plain element like the buttons of the status bar: a `Button` would add a focus
        // stop to the bar. It takes the press like the window buttons do, so the bar does not
        // turn a click with the smallest motion into a window move.
        let menu = div()
            .id("app-menu-button")
            .flex()
            .items_center()
            .justify_center()
            .p_0p5()
            .rounded_sm()
            .cursor_pointer()
            .text_color(muted)
            .hover(move |style| style.bg(hover_surface).text_color(hover_text))
            .tooltip(|window, cx| Tooltip::new("Menu").build(window, cx))
            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
            })
            .on_click(Self::open_menu)
            .child(Icon::new(LucideIcon::Menu).small());
        let mut content = div()
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .min_w(px(0.0))
            .child(menu);
        if shows_title(decorations) {
            content = content.child(
                div()
                    .min_w(px(0.0))
                    .truncate()
                    .text_xs()
                    .text_color(muted)
                    .child(self.title.clone()),
            );
        }
        div().size_full().child(
            TitleBar::new()
                .h(rems(TITLE_BAR_REMS))
                .pl(px(6.0))
                .on_close_window(move |_, window, cx| {
                    // The same path as File → Close Window: ask about edits no backup covers,
                    // save the session, then close.
                    let close_now = workspace
                        .update(cx, |workspace, cx| {
                            workspace.request_window_close(window, cx)
                        })
                        .unwrap_or(true);
                    if close_now {
                        window.remove_window();
                    }
                })
                .child(content),
        )
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::{Decorations, Tiling};

    use super::{TITLE_BAR_REMS, is_shown, modal_top_inset_rems, shows_title};

    #[test]
    fn the_title_is_left_to_the_system_under_server_side_decorations() {
        assert!(!shows_title(Decorations::Server));
        assert!(shows_title(Decorations::Client {
            tiling: Tiling::default()
        }));
        assert!(shows_title(Decorations::Client {
            tiling: Tiling::tiled()
        }));
    }

    #[test]
    fn modal_backdrops_leave_the_bar_uncovered() {
        if is_shown() {
            assert!((modal_top_inset_rems() - TITLE_BAR_REMS).abs() < f32::EPSILON);
        } else {
            assert!(modal_top_inset_rems().abs() < f32::EPSILON);
        }
        assert_eq!(is_shown(), !cfg!(target_os = "macos"));
    }
}
