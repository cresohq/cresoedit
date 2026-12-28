use std::{cell::Cell, rc::Rc};

use gpui::{App, Bounds, Div, ElementId, Length, Pixels, Window, prelude::FluentBuilder as _, px};

use gpui_base::{Placement, Positioner};

use crate::{ElementExt as _, list::ItemsHeight, popover::DROPDOWN_OFFSET};

/// Where a dropdown list was placed while it is open, and how tall its items
/// may be for it to stay on that side of its trigger.
#[derive(Clone, Default)]
pub(crate) struct MenuSide {
    side: Rc<Cell<Option<Placement>>>,
    /// Where the menu was placed, before its enter motion.
    placed: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// The items' height when the menu at its own height fits on neither
    /// side of the trigger: the room on the side it was placed on.
    items_max_h: Rc<Cell<Option<Pixels>>>,
}

impl MenuSide {
    pub(crate) fn reset(&self) {
        self.side.set(None);
        self.placed.set(None);
        self.items_max_h.set(None);
    }

    /// `max_h`, or less where the menu would not fit beside its trigger.
    pub(crate) fn items_max_h(&self, max_h: Length) -> Length {
        self.items_max_h.get().map_or(max_h, Length::from)
    }

    /// After the menu was placed beside `trigger`: when it was pushed over the
    /// trigger for want of room on both sides, shortens its items by as much,
    /// so that from the next frame it fits on the side with more room.
    fn fit(&self, trigger: Bounds<Pixels>, items: &ItemsHeight, window: &Window) {
        let Some(placed) = self.placed.get() else {
            return;
        };
        let overlap = match self.side.get() {
            Some(Placement::Bottom) => trigger.bottom() + DROPDOWN_OFFSET - placed.top(),
            Some(Placement::Top) => placed.bottom() - (trigger.top() - DROPDOWN_OFFSET),
            _ => return,
        };
        let Some(height) = items.drawn.get() else {
            return;
        };
        if overlap < px(1.) || height <= px(0.) {
            return;
        }
        let max_h = (height - overlap).max(px(0.));
        self.items_max_h.set(Some(max_h));
        // The held height keeps a menu above its trigger as tall: hold it at
        // the new one.
        items.held.set(Some(max_h));
        window.on_next_frame(|window, _| window.refresh());
    }
}

pub(crate) fn menu_popup(
    menu_side: &MenuSide,
    id: impl Into<ElementId>,
    bounds: Bounds<Pixels>,
    items: ItemsHeight,
    surface: Div,
    cx: &App,
) -> Positioner {
    let side = menu_side.clone();
    let fit = menu_side.clone();
    let surface = surface.on_prepaint(move |_, window, _| fit.fit(bounds, &items, window));
    crate::popover::dropdown_popup(id, bounds, surface, cx)
        .when_some(side.side.get(), |popup, placement| {
            popup.placement(placement)
        })
        .on_position(move |position| {
            if side.side.get().is_none() {
                side.side.set(position.placement);
            }
            side.placed.set(Some(position.bounds));
        })
}
