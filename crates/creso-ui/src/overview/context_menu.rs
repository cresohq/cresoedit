//! The menu a right click opens in the overview, where the mouse is.

use creso_kit::component::menu::PopupMenu;
use creso_kit::{
    AnyElement, App, Context, DismissEvent, Entity, Focusable as _, IntoElement as _,
    ParentElement as _, Pixels, Point, Subscription, Window, anchored, deferred, px,
};

use super::Overview;

/// An open menu. It is gone once it is dropped.
pub(super) struct ContextMenu {
    menu: Entity<PopupMenu>,
    position: Point<Pixels>,
    _closed: Subscription,
}

impl ContextMenu {
    pub(super) fn render(&self) -> AnyElement {
        deferred(
            anchored()
                .position(self.position)
                .snap_to_window_with_margin(px(8.0))
                .child(self.menu.clone()),
        )
        .with_priority(1)
        .into_any_element()
    }
}

impl Overview {
    /// Opens a menu with the items of `build` at `position`.
    pub(super) fn open_menu(
        &mut self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
        build: impl FnOnce(PopupMenu, &App) -> PopupMenu,
    ) {
        // The focus goes back there.
        let focused = window.focused(cx);
        let menu = PopupMenu::build(window, cx, |menu, _, cx| {
            let menu = build(menu, cx);
            match focused {
                Some(focused) => menu.action_context(focused),
                None => menu,
            }
        });
        menu.focus_handle(cx).focus(window, cx);
        let closed = cx.subscribe(&menu, |this, closed, _: &DismissEvent, cx| {
            // Another right click may have opened the next one already.
            if (this.context_menu.as_ref()).is_some_and(|open| open.menu == closed) {
                this.context_menu = None;
                cx.notify();
            }
        });
        self.context_menu = Some(ContextMenu {
            menu,
            position,
            _closed: closed,
        });
        cx.notify();
    }
}
