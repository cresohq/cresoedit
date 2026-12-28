//! Short forms for building the menus these tests open.

use creso_kit::component::menu::{PopupMenu, PopupMenuItem};
use creso_kit::{Action, Context, SharedString, Window};

pub(crate) trait MenuItems: Sized {
    fn menu(self, label: impl Into<SharedString>, action: Box<dyn Action>) -> Self;
    fn menu_with_check(
        self,
        label: impl Into<SharedString>,
        checked: bool,
        action: Box<dyn Action>,
    ) -> Self;
    fn menu_with_disabled(
        self,
        label: impl Into<SharedString>,
        action: Box<dyn Action>,
        disabled: bool,
    ) -> Self;
    fn submenu(
        self,
        label: impl Into<SharedString>,
        window: &mut Window,
        cx: &mut Context<PopupMenu>,
        f: impl FnOnce(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu,
    ) -> Self;
}

impl MenuItems for PopupMenu {
    fn menu(self, label: impl Into<SharedString>, action: Box<dyn Action>) -> Self {
        self.item(PopupMenuItem::new(label).action(action))
    }

    fn menu_with_check(
        self,
        label: impl Into<SharedString>,
        checked: bool,
        action: Box<dyn Action>,
    ) -> Self {
        self.item(PopupMenuItem::new(label).checked(checked).action(action))
    }

    fn menu_with_disabled(
        self,
        label: impl Into<SharedString>,
        action: Box<dyn Action>,
        disabled: bool,
    ) -> Self {
        self.item(PopupMenuItem::new(label).disabled(disabled).action(action))
    }

    fn submenu(
        self,
        label: impl Into<SharedString>,
        window: &mut Window,
        cx: &mut Context<PopupMenu>,
        f: impl FnOnce(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu,
    ) -> Self {
        self.item(PopupMenuItem::submenu(
            label,
            PopupMenu::build(window, cx, f),
        ))
    }
}
