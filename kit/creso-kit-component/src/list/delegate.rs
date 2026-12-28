// Modified for creso-kit; see kit/ORIGIN.md.
use gpui::{
    AnyElement, App, Context, IntoElement, ParentElement as _, SharedString, Styled as _, Window,
};

use crate::{ActiveTheme as _, Icon, IconName, IndexPath, Selectable, h_flex, list::ListState};

/// A delegate for the List.
#[allow(unused)]
pub trait ListDelegate: Sized + 'static {
    type Item: Selectable + IntoElement;

    /// Return the number of sections in the list, default is 1.
    ///
    /// Min value is 1.
    fn sections_count(&self, cx: &App) -> usize {
        1
    }

    /// Return the number of items in the section at the given index.
    ///
    /// NOTE: Only the sections with items_count > 0 will be rendered. If the section has 0 items,
    /// the section header and footer will also be skipped.
    fn items_count(&self, section: usize, cx: &App) -> usize;

    /// Render the item at the given index.
    ///
    /// Return None will skip the item.
    ///
    /// NOTE: Every item should have same height.
    fn render_item(
        &mut self,
        ix: IndexPath,
        window: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> Option<Self::Item>;

    /// Return the accessible name of the item at the given index, default is None.
    ///
    /// The name goes on the row that carries the list item role, so assistive
    /// technology reads it instead of an unnamed row.
    fn item_accessibility_label(&self, ix: IndexPath, cx: &App) -> Option<SharedString> {
        None
    }

    /// Return true if the item at the given index cannot be selected, default
    /// is false.
    ///
    /// A disabled item ignores clicks, the arrow keys pass over it, and a
    /// [multiple selection](ListState::multiple) never includes it, though a
    /// Select All or Shift range spans it. Return the same value the item
    /// gives `ListItem::disabled`. Called once per visible item while
    /// painting, so it must be O(1).
    fn is_item_disabled(&self, ix: IndexPath, cx: &App) -> bool {
        false
    }

    /// Render the section header at the given index, default is None.
    ///
    /// NOTE: Every header should have same height.
    fn render_section_header(
        &mut self,
        section: usize,
        window: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> Option<impl IntoElement> {
        None::<AnyElement>
    }

    /// Render the section footer at the given index, default is None.
    ///
    /// NOTE: Every footer should have same height.
    fn render_section_footer(
        &mut self,
        section: usize,
        window: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> Option<impl IntoElement> {
        None::<AnyElement>
    }

    /// Return a Element to show when list is empty.
    fn render_empty(
        &mut self,
        window: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> impl IntoElement {
        h_flex()
            .size_full()
            .justify_center()
            .text_color(cx.theme().muted_foreground.opacity(0.6))
            .child(Icon::new(IconName::Inbox).size_12())
            .into_any_element()
    }

    /// Set the selected index, just store the ix, don't confirm.
    fn set_selected_index(
        &mut self,
        ix: Option<IndexPath>,
        window: &mut Window,
        cx: &mut Context<ListState<Self>>,
    );

    /// Set the confirm and give the selected index,
    /// this is means user have clicked the item or pressed Enter.
    ///
    /// This will always to `set_selected_index` before confirm.
    fn confirm(&mut self, secondary: bool, window: &mut Window, cx: &mut Context<ListState<Self>>) {
    }
}
