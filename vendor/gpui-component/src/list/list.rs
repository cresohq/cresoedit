use std::ops::Range;

use crate::actions::{Cancel, Confirm, SelectDown, SelectUp};
use crate::list::cache::{MeasuredEntrySize, RowEntry, RowsCache};
use crate::{IndexPath, Selectable, Sizable, StyledExt};
use crate::{Size, scroll::Scrollbar, v_flex};
use crate::{VirtualListScrollHandle, list::ListDelegate, v_virtual_list};
use gpui::{
    App, AvailableSpace, ClickEvent, Context, DefiniteLength, EdgesRefinement, EventEmitter,
    ListSizingBehavior, RenderOnce, Role, ScrollStrategy, SharedString, StatefulInteractiveElement,
    StyleRefinement, px, size,
};
use gpui::{
    Entity, FocusHandle, Focusable, InteractiveElement, IntoElement, KeyBinding, Length,
    ParentElement, Render, Styled, Window, div, prelude::FluentBuilder,
};
use gpui_base::TestSupportExt as _;

pub(crate) fn init(cx: &mut App) {
    let context: Option<&str> = Some("List");
    cx.bind_keys([
        KeyBinding::new("escape", Cancel, context),
        KeyBinding::new("enter", Confirm { secondary: false }, context),
        KeyBinding::new(
            if cx.platform_info().is_mac() {
                "cmd-enter"
            } else {
                "ctrl-enter"
            },
            Confirm { secondary: true },
            context,
        ),
        KeyBinding::new("up", SelectUp, context),
        KeyBinding::new("down", SelectDown, context),
    ]);
}

#[derive(Clone)]
pub enum ListEvent {
    /// Move to select item.
    Select(IndexPath),
    /// Click on item or pressed Enter.
    Confirm(IndexPath),
    /// Pressed ESC to deselect the item.
    Cancel,
}

struct ListOptions {
    #[cfg(test)]
    scroll_bounce: bool,
    size: Size,
    scrollbar_visible: bool,
    max_height: Option<Length>,
    paddings: EdgesRefinement<DefiniteLength>,
}

impl Default for ListOptions {
    fn default() -> Self {
        Self {
            #[cfg(test)]
            scroll_bounce: gpui_base::ScrollBounce::enabled_by_default(),
            size: Size::default(),
            scrollbar_visible: true,
            max_height: None,
            paddings: EdgesRefinement::default(),
        }
    }
}

/// The state for List.
///
/// List required all items has the same height.
pub struct ListState<D: ListDelegate> {
    pub(crate) focus_handle: FocusHandle,
    options: ListOptions,
    delegate: D,
    scroll_handle: VirtualListScrollHandle,
    rows_cache: RowsCache,
    selected_index: Option<IndexPath>,
    item_to_measure_index: IndexPath,
    deferred_scroll_to_index: Option<(IndexPath, ScrollStrategy)>,
    reset_on_cancel: bool,
}

impl<D> ListState<D>
where
    D: ListDelegate,
{
    pub fn new(delegate: D, cx: &mut Context<Self>) -> Self {
        Self {
            focus_handle: cx.focus_handle(),
            options: ListOptions::default(),
            delegate,
            rows_cache: RowsCache::default(),
            selected_index: None,
            item_to_measure_index: IndexPath::default(),
            deferred_scroll_to_index: None,
            scroll_handle: VirtualListScrollHandle::new(),
            reset_on_cancel: true,
        }
    }

    pub fn delegate(&self) -> &D {
        &self.delegate
    }

    pub fn delegate_mut(&mut self) -> &mut D {
        &mut self.delegate
    }

    /// Focus the list.
    pub fn focus(&mut self, window: &mut Window, cx: &mut App) {
        self.focus_handle(cx).focus(window, cx);
    }

    /// Set the selected index of the list,
    /// this will also scroll to the selected item.
    pub(crate) fn _set_selected_index(
        &mut self,
        ix: Option<IndexPath>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_selected_index(ix, window, cx);
        self.scroll_to_selected_item(window, cx);
    }

    /// Set the selected index of the list,
    /// this method will not scroll to the selected item.
    pub fn set_selected_index(
        &mut self,
        ix: Option<IndexPath>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.selected_index = ix;
        self.delegate.set_selected_index(ix, window, cx);
    }

    /// The selected item.
    pub fn selected_index(&self) -> Option<IndexPath> {
        self.selected_index
    }

    /// Set a specific list item for measurement.
    ///
    /// If the item is absent, measure the first item in the first non-empty section.
    pub fn set_item_to_measure_index(
        &mut self,
        ix: IndexPath,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.item_to_measure_index = ix;
        cx.notify();
    }

    /// Scroll to the item at the given index.
    pub fn scroll_to_item(
        &mut self,
        ix: IndexPath,
        strategy: ScrollStrategy,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if ix.section == 0 && ix.row == 0 {
            // If the item is the first item, scroll to the top.
            //
            // The top is applied to the offset right away, so an earlier
            // deferred target must be dropped: the next frame would resolve it
            // and scroll away from the top again.
            self.deferred_scroll_to_index = None;
            let mut offset = self.scroll_handle.base_handle().offset();
            offset.y = px(0.);
            self.scroll_handle.base_handle().set_offset(offset);
            cx.notify();
            return;
        }
        self.deferred_scroll_to_index = Some((ix, strategy));
        cx.notify();
    }

    pub fn scroll_to_selected_item(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(ix) = self.selected_index {
            self.deferred_scroll_to_index = Some((ix, ScrollStrategy::Top));
            cx.notify();
        }
    }

    pub(crate) fn on_action_cancel(
        &mut self,
        _: &Cancel,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.propagate();
        if self.reset_on_cancel {
            self._set_selected_index(None, window, cx);
        }

        cx.emit(ListEvent::Cancel);
        cx.notify();
    }

    pub(crate) fn on_action_confirm(
        &mut self,
        confirm: &Confirm,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.rows_cache.len() == 0 {
            return;
        }

        let Some(ix) = self.selected_index else {
            return;
        };

        self.delegate.set_selected_index(Some(ix), window, cx);
        self.delegate.confirm(confirm.secondary, window, cx);
        cx.emit(ListEvent::Confirm(ix));
        cx.notify();
    }

    fn select_item(&mut self, ix: IndexPath, window: &mut Window, cx: &mut Context<Self>) {
        self.selected_index = Some(ix);
        self.delegate.set_selected_index(Some(ix), window, cx);
        self.scroll_to_selected_item(window, cx);
        cx.emit(ListEvent::Select(ix));
        cx.notify();
    }

    pub(crate) fn on_action_select_prev(
        &mut self,
        _: &SelectUp,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.rows_cache.len() == 0 {
            return;
        }

        if let Some(ix) = self.adjacent_enabled_item(false, cx) {
            self.select_item(ix, window, cx);
        }
    }

    pub(crate) fn on_action_select_next(
        &mut self,
        _: &SelectDown,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.rows_cache.len() == 0 {
            return;
        }

        if let Some(ix) = self.adjacent_enabled_item(true, cx) {
            self.select_item(ix, window, cx);
        }
    }

    /// The next item that is not disabled, wrapping at the ends, or `None`
    /// when every item is disabled.
    fn adjacent_enabled_item(&self, forward: bool, cx: &App) -> Option<IndexPath> {
        let mut ix = self.selected_index;
        for _ in 0..self.rows_cache.items_count() {
            let next = if forward {
                self.rows_cache.next(ix)
            } else {
                self.rows_cache.prev(ix)
            };
            if !self.delegate.is_item_disabled(next, cx) {
                return Some(next);
            }
            ix = Some(next);
        }
        None
    }

    fn prepare_items_if_needed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let sections_count = self.delegate.sections_count(cx).max(1);
        let mut measured_size = MeasuredEntrySize::default();

        // Measure the item_height and section header/footer height.
        let available_space = size(AvailableSpace::MinContent, AvailableSpace::MinContent);
        // Use the fallback for this measurement without overwriting the caller's configured index.
        let requested = self.item_to_measure_index;
        let item_to_measure = if requested.section < sections_count
            && requested.row < self.delegate.items_count(requested.section, cx)
        {
            Some(requested)
        } else {
            (0..sections_count)
                .find(|section| self.delegate.items_count(*section, cx) > 0)
                .map(|section| IndexPath::default().section(section))
        };
        // Empty sections are skipped, so section 0 may render no header or
        // footer. Measure the section the sample row comes from instead.
        let section_to_measure = item_to_measure.map(|ix| ix.section).unwrap_or(0);
        if let Some(index) = item_to_measure {
            measured_size.item_size = self
                .render_list_item(index, window, cx)
                .into_any_element()
                .layout_as_root(available_space, window, cx);
        }

        if let Some(mut el) = self
            .delegate
            .render_section_header(section_to_measure, window, cx)
            .map(|r| r.into_any_element())
        {
            measured_size.section_header_size = el.layout_as_root(available_space, window, cx);
        }
        if let Some(mut el) = self
            .delegate
            .render_section_footer(section_to_measure, window, cx)
            .map(|r| r.into_any_element())
        {
            measured_size.section_footer_size = el.layout_as_root(available_space, window, cx);
        }

        self.rows_cache
            .prepare_if_needed(sections_count, measured_size, cx, |section_ix, cx| {
                self.delegate.items_count(section_ix, cx)
            });
    }

    fn render_list_item(
        &mut self,
        ix: IndexPath,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let disabled = self.delegate.is_item_disabled(ix, cx);
        let position = self.rows_cache.item_position_of(&ix);
        let selected = self.selected_index.map(|s| s.eq_row(ix)).unwrap_or(false);
        let id = SharedString::from(format!("list-item-{}", ix));

        let total_items = self.rows_cache.items_count();
        let position_in_set = position.unwrap_or(ix.row + 1);
        let accessibility_label = self.delegate.item_accessibility_label(ix, cx);

        div()
            .id(id)
            .test_support()
            .role(Role::ListItem)
            .when_some(accessibility_label, |this, label| this.aria_label(label))
            .aria_position_in_set(position_in_set)
            .aria_size_of_set(total_items)
            .aria_selected(selected)
            .w_full()
            .relative()
            .overflow_hidden()
            .children(
                self.delegate
                    .render_item(ix, window, cx)
                    .map(|item| item.selected(selected)),
            )
            .when(!disabled, |this| {
                this.on_click(cx.listener(move |this, e: &ClickEvent, window, cx| {
                    this.selected_index = Some(ix);
                    this.on_action_confirm(
                        &Confirm {
                            secondary: e.modifiers().secondary(cx),
                        },
                        window,
                        cx,
                    );
                }))
            })
    }

    fn render_items(
        &mut self,
        items_count: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let rows_cache = self.rows_cache.clone();
        let scrollbar_visible = self.options.scrollbar_visible;
        let scroll_handle = self.scroll_handle.clone();
        let item_to_measure_index = rows_cache
            .position_of(&self.item_to_measure_index)
            .or_else(|| rows_cache.first_entry_position())
            .unwrap_or(0);

        v_flex()
            .flex_grow_1()
            .relative()
            .size_full()
            .when_some(self.options.max_height, |this, h| this.max_h(h))
            .overflow_hidden()
            .when(items_count == 0, |this| {
                this.child(self.delegate.render_empty(window, cx))
            })
            .when(items_count > 0, {
                |this| {
                    this.child(
                        v_virtual_list(
                            cx.entity(),
                            "virtual-list",
                            rows_cache.entries_sizes.clone(),
                            move |list, visible_range: Range<usize>, window, cx| {
                                // NOTE: Here the v_virtual_list would not able to have gap_y,
                                // because the section header, footer is always have rendered as a empty child item,
                                // even the delegate give a None result.

                                visible_range
                                    .map(|ix| {
                                        let Some(entry) = rows_cache.get(ix) else {
                                            return div();
                                        };

                                        div().children(match entry {
                                            RowEntry::Entry(index) => Some(
                                                list.render_list_item(index, window, cx)
                                                    .into_any_element(),
                                            ),
                                            RowEntry::SectionHeader(section_ix) => list
                                                .delegate_mut()
                                                .render_section_header(section_ix, window, cx)
                                                .map(|r| r.into_any_element()),
                                            RowEntry::SectionFooter(section_ix) => list
                                                .delegate_mut()
                                                .render_section_footer(section_ix, window, cx)
                                                .map(|r| r.into_any_element()),
                                        })
                                    })
                                    .collect::<Vec<_>>()
                            },
                        )
                        .with_item_to_measure_index(item_to_measure_index)
                        .paddings(self.options.paddings.clone())
                        .when(self.options.max_height.is_some(), |this| {
                            this.with_sizing_behavior(ListSizingBehavior::Infer)
                        })
                        .track_scroll(&scroll_handle)
                        .map(|list| {
                            let bounce = gpui_base::ScrollBounce::new(
                                "list-scroll-bounce",
                                &scroll_handle,
                                list,
                            );
                            #[cfg(test)]
                            let bounce = bounce.enabled(self.options.scroll_bounce);
                            bounce
                        })
                        .into_any_element(),
                    )
                }
            })
            .when(scrollbar_visible, |this| {
                this.child(Scrollbar::vertical(&scroll_handle).viewport_from_layout())
            })
    }
}

impl<D> Focusable for ListState<D>
where
    D: ListDelegate,
{
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}
impl<D> EventEmitter<ListEvent> for ListState<D> where D: ListDelegate {}
impl<D> Render for ListState<D>
where
    D: ListDelegate,
{
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.prepare_items_if_needed(window, cx);

        // Scroll to the selected item if it is set.
        if let Some((ix, strategy)) = self.deferred_scroll_to_index.take() {
            if let Some(item_ix) = self.rows_cache.position_of(&ix) {
                self.scroll_handle.scroll_to_item(item_ix, strategy);
            }
        }

        let items_count = self.rows_cache.items_count();

        v_flex()
            .key_context("List")
            .id("list-state")
            .track_focus(&self.focus_handle)
            .role(Role::List)
            .size_full()
            .relative()
            .overflow_hidden()
            .on_action(cx.listener(Self::on_action_cancel))
            .on_action(cx.listener(Self::on_action_confirm))
            .on_action(cx.listener(Self::on_action_select_next))
            .on_action(cx.listener(Self::on_action_select_prev))
            .child(self.render_items(items_count, window, cx))
    }
}

/// The List element.
#[derive(IntoElement)]
pub struct List<D: ListDelegate + 'static> {
    state: Entity<ListState<D>>,
    style: StyleRefinement,
    options: ListOptions,
}

impl<D> List<D>
where
    D: ListDelegate + 'static,
{
    /// Create a new List element with the given ListState entity.
    pub fn new(state: &Entity<ListState<D>>) -> Self {
        Self {
            state: state.clone(),
            style: StyleRefinement::default(),
            options: ListOptions::default(),
        }
    }

    /// Bounce at the vertical boundaries on every platform, not only on macOS.
    #[cfg(test)]
    fn scroll_bounce(mut self, enabled: bool) -> Self {
        self.options.scroll_bounce = enabled;
        self
    }
}

impl<D> Styled for List<D>
where
    D: ListDelegate + 'static,
{
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl<D> Sizable for List<D>
where
    D: ListDelegate + 'static,
{
    fn with_size(mut self, size: impl Into<Size>) -> Self {
        self.options.size = size.into();
        self
    }
}

impl<D> RenderOnce for List<D>
where
    D: ListDelegate + 'static,
{
    fn render(mut self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        // Take paddings, max_height to options, and clear them from style,
        // because they would be applied to the inner virtual list.
        self.options.paddings = self.style.padding.clone();
        self.options.max_height = self.style.max_size.height;
        self.style.padding = EdgesRefinement::default();
        self.style.max_size.height = None;

        self.state.update(cx, |state, _| {
            state.options = self.options;
        });

        div()
            .id("list")
            .size_full()
            .refine_style(&self.style)
            .child(self.state.clone())
    }
}

#[cfg(test)]
mod measurement_tests {
    use super::*;
    use gpui::{AppContext as _, Element, TestAppContext};

    /// A row that is only as large as the test asks.
    #[derive(IntoElement)]
    struct TestItem(gpui::Div);

    impl TestItem {
        fn new() -> Self {
            Self(div())
        }
    }

    impl Styled for TestItem {
        fn style(&mut self) -> &mut StyleRefinement {
            self.0.style()
        }
    }

    impl Selectable for TestItem {
        fn selected(self, _: bool) -> Self {
            self
        }

        fn is_selected(&self) -> bool {
            false
        }
    }

    impl RenderOnce for TestItem {
        fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
            self.0
        }
    }

    struct Delegate {
        counts: Vec<usize>,
    }

    impl ListDelegate for Delegate {
        type Item = TestItem;
        fn sections_count(&self, _: &App) -> usize {
            self.counts.len()
        }
        fn items_count(&self, section: usize, _: &App) -> usize {
            self.counts[section]
        }
        fn set_selected_index(
            &mut self,
            _: Option<IndexPath>,
            _: &mut Window,
            _: &mut Context<ListState<Self>>,
        ) {
        }
        fn render_item(
            &mut self,
            index: IndexPath,
            _: &mut Window,
            _: &mut Context<ListState<Self>>,
        ) -> Option<TestItem> {
            (index.row < *self.counts.get(index.section)?)
                .then(|| TestItem::new().h(px(if index.row == 0 { 36. } else { 48. })))
        }
    }

    struct BounceList(Entity<ListState<Delegate>>);

    impl Render for BounceList {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .w(px(240.))
                .h(px(200.))
                .child(List::new(&self.0).scroll_bounce(true).size_full())
        }
    }

    #[gpui::test]
    fn scroll_bounce_list_accepts_a_reverse_wheel_during_return(cx: &mut TestAppContext) {
        cx.update(crate::init);
        let (view, cx) = cx.add_window_view(|window, cx| {
            BounceList(cx.new(|cx| ListState::new(Delegate { counts: vec![40] }, cx)))
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let state = view.read_with(cx, |view, _| view.0.clone());
        let wheel = |cx: &mut gpui::VisualTestContext, dy| {
            cx.simulate_event(gpui::ScrollEvent {
                position: gpui::point(px(100.), px(100.)),
                delta: gpui::ScrollDelta::Lines(gpui::point(0., dy)),
                ..Default::default()
            });
        };
        for (dy, phase) in [
            (-10000., gpui::TouchPhase::Started),
            (0., gpui::TouchPhase::Ended),
        ] {
            cx.simulate_event(gpui::ScrollEvent {
                position: gpui::point(px(100.), px(100.)),
                delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(dy))),
                touch_phase: phase,
                ..Default::default()
            });
        }
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let end = state.read_with(cx, |state, _| state.scroll_handle.offset().y);
        assert!(end < px(0.));
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(200));
        cx.update(|window, cx| window.draw(cx).clear(cx));
        wheel(cx, 2.);
        assert!(state.read_with(cx, |state, _| state.scroll_handle.offset().y) > end);
    }

    #[gpui::test]
    fn scrolling_to_the_top_supersedes_a_pending_scroll(cx: &mut TestAppContext) {
        cx.update(crate::init);
        let window = cx.add_empty_window();
        window.draw(
            gpui::point(px(0.), px(0.)),
            size(px(300.), px(300.)),
            |window, cx| {
                let list = cx.new(|cx| ListState::new(Delegate { counts: vec![40] }, cx));
                list.update(cx, |list, cx| {
                    list.prepare_items_if_needed(window, cx);
                    // Queue a scroll to a row below the first screen.
                    list.scroll_to_item(IndexPath::new(20), ScrollStrategy::Top, window, cx);
                    assert!(list.deferred_scroll_to_index.is_some());

                    // A jump to the top applies right away, so the queued
                    // target must not be resolved on the next frame and scroll
                    // away from the top again.
                    list.scroll_to_item(IndexPath::default(), ScrollStrategy::Top, window, cx);
                    assert!(
                        list.deferred_scroll_to_index.is_none(),
                        "the jump to the top supersedes the pending scroll"
                    );
                });
                div()
            },
        );
    }

    #[gpui::test]
    fn measures_an_existing_row_when_the_requested_item_is_absent(cx: &mut TestAppContext) {
        cx.update(crate::init);
        let window = cx.add_empty_window();
        window.draw(
            gpui::point(px(0.), px(0.)),
            size(px(300.), px(300.)),
            |window, cx| {
                let list = cx.new(|cx| ListState::new(Delegate { counts: vec![0, 2] }, cx));
                list.update(cx, |list, cx| {
                    for (requested, expected_height) in [
                        (IndexPath::default(), 36.),
                        (IndexPath::new(1).section(1), 48.),
                        (IndexPath::new(99).section(1), 36.),
                        (IndexPath::new(0).section(99), 36.),
                    ] {
                        list.set_item_to_measure_index(requested, window, cx);
                        list.prepare_items_if_needed(window, cx);
                        let position = list
                            .rows_cache
                            .position_of(&IndexPath::new(0).section(1))
                            .unwrap();
                        assert_eq!(
                            list.rows_cache.entries_sizes[position].height,
                            px(expected_height)
                        );
                        assert_eq!(list.item_to_measure_index, requested);
                    }
                    let requested = IndexPath::new(1).section(1);
                    list.set_item_to_measure_index(requested, window, cx);
                    // Filtering removes the requested row, then all rows, before restoring it.
                    for (counts, expected_height) in [
                        (vec![0, 2], Some(48.)),
                        (vec![0, 1], Some(36.)),
                        (vec![0, 0], None),
                        (vec![0, 2], Some(48.)),
                    ] {
                        list.delegate.counts = counts;
                        list.prepare_items_if_needed(window, cx);
                        if let Some(height) = expected_height {
                            let position = list
                                .rows_cache
                                .position_of(&IndexPath::new(0).section(1))
                                .unwrap();
                            assert_eq!(list.rows_cache.entries_sizes[position].height, px(height));
                        } else {
                            assert_eq!(list.rows_cache.items_count(), 0);
                            assert!(list.rows_cache.entries_sizes.is_empty());
                        }
                        assert_eq!(list.item_to_measure_index, requested);
                    }
                });
                div()
            },
        );
    }

    #[gpui::test]
    fn list_state_has_list_role(cx: &mut TestAppContext) {
        cx.update(crate::init);
        let window = cx.add_empty_window();
        window.draw(
            gpui::point(px(0.), px(0.)),
            size(px(300.), px(300.)),
            |window, cx| {
                let list = cx.new(|cx| ListState::new(Delegate { counts: vec![2] }, cx));
                list.update(cx, |list, cx| {
                    let element = list.render(window, cx).into_element();
                    assert_eq!(element.a11y_role(), Some(Role::List));
                });
                div()
            },
        );
    }

    struct SectionedDelegate {
        counts: Vec<usize>,
    }

    impl ListDelegate for SectionedDelegate {
        type Item = TestItem;
        fn sections_count(&self, _: &App) -> usize {
            self.counts.len()
        }
        fn items_count(&self, section: usize, _: &App) -> usize {
            self.counts[section]
        }
        fn set_selected_index(
            &mut self,
            _: Option<IndexPath>,
            _: &mut Window,
            _: &mut Context<ListState<Self>>,
        ) {
        }
        fn render_item(
            &mut self,
            index: IndexPath,
            _: &mut Window,
            _: &mut Context<ListState<Self>>,
        ) -> Option<TestItem> {
            Some(TestItem::new())
        }
        fn render_section_header(
            &mut self,
            section: usize,
            _: &mut Window,
            _: &mut Context<ListState<Self>>,
        ) -> Option<impl IntoElement> {
            self.has_rows(section).then(|| div().h(px(24.)))
        }
        fn render_section_footer(
            &mut self,
            section: usize,
            _: &mut Window,
            _: &mut Context<ListState<Self>>,
        ) -> Option<impl IntoElement> {
            self.has_rows(section).then(|| div().h(px(16.)))
        }
    }

    impl SectionedDelegate {
        /// Empty sections are not rendered, so this delegate renders no
        /// header or footer for them.
        fn has_rows(&self, section: usize) -> bool {
            self.counts.get(section).copied().unwrap_or(0) > 0
        }
    }

    #[gpui::test]
    fn measures_section_chrome_from_a_section_that_renders(cx: &mut TestAppContext) {
        cx.update(crate::init);
        let window = cx.add_empty_window();
        window.draw(
            gpui::point(px(0.), px(0.)),
            size(px(300.), px(300.)),
            |window, cx| {
                for counts in [vec![0, 2], vec![2, 0]] {
                    let list = cx.new(|cx| {
                        ListState::new(
                            SectionedDelegate {
                                counts: counts.clone(),
                            },
                            cx,
                        )
                    });
                    list.update(cx, |list, cx| {
                        list.prepare_items_if_needed(window, cx);
                        let section = counts.iter().position(|count| *count > 0).unwrap();
                        for (entry, expected) in [
                            (RowEntry::SectionHeader(section), px(24.)),
                            (RowEntry::SectionFooter(section), px(16.)),
                        ] {
                            let position = list
                                .rows_cache
                                .entities
                                .iter()
                                .position(|row| *row == entry)
                                .unwrap_or_else(|| panic!("{counts:?} renders {entry:?}"));
                            assert_eq!(
                                list.rows_cache.entries_sizes[position].height, expected,
                                "{counts:?} measures {entry:?}"
                            );
                        }
                    });
                }
                div()
            },
        );
    }

    #[gpui::test]
    fn list_rows_are_numbered_across_sections(cx: &mut TestAppContext) {
        cx.update(crate::init);
        let window = cx.add_empty_window();
        window.draw(
            gpui::point(px(0.), px(0.)),
            size(px(300.), px(300.)),
            |window, cx| {
                let list = cx.new(|cx| ListState::new(Delegate { counts: vec![2, 3] }, cx));
                list.update(cx, |list, cx| {
                    list.prepare_items_if_needed(window, cx);
                    for (index, position) in [
                        (IndexPath::new(0), 1),
                        (IndexPath::new(1), 2),
                        (IndexPath::new(0).section(1), 3),
                        (IndexPath::new(2).section(1), 5),
                    ] {
                        let element = list.render_list_item(index, window, cx).into_element();
                        let mut node = gpui::accesskit::Node::new(element.a11y_role().unwrap());
                        element.write_a11y_info(&mut node);
                        assert_eq!(
                            node.position_in_set(),
                            Some(position),
                            "position of {index}"
                        );
                        assert_eq!(node.size_of_set(), Some(5), "set size for {index}");
                    }
                });
                div()
            },
        );
    }

    /// Three rows, of which the second is disabled.
    struct Choices;

    impl ListDelegate for Choices {
        type Item = TestItem;

        fn items_count(&self, _: usize, _: &App) -> usize {
            3
        }

        fn is_item_disabled(&self, ix: IndexPath, _: &App) -> bool {
            ix.row == 1
        }

        fn set_selected_index(
            &mut self,
            _: Option<IndexPath>,
            _: &mut Window,
            _: &mut Context<ListState<Self>>,
        ) {
        }

        fn render_item(
            &mut self,
            _: IndexPath,
            _: &mut Window,
            _: &mut Context<ListState<Self>>,
        ) -> Option<TestItem> {
            Some(TestItem::new().h(px(20.)))
        }
    }

    struct ChoicesView(Entity<ListState<Choices>>);

    impl Render for ChoicesView {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .w(px(240.))
                .h(px(200.))
                .child(List::new(&self.0).size_full())
        }
    }

    /// Clicks the row `row` of [`Choices`] and returns the confirmed items.
    fn confirmed_by_click(
        cx: &mut TestAppContext,
        row: usize,
    ) -> (Vec<IndexPath>, Option<IndexPath>) {
        cx.update(crate::init);
        let (view, cx) =
            cx.add_window_view(|window, cx| ChoicesView(cx.new(|cx| ListState::new(Choices, cx))));
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let list = view.read_with(cx, |view, _| view.0.clone());
        let confirmed = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let _subscription = cx.update(|_, cx| {
            let confirmed = confirmed.clone();
            cx.subscribe(&list, move |_, event: &ListEvent, _| {
                if let ListEvent::Confirm(ix) = event {
                    confirmed.borrow_mut().push(*ix);
                }
            })
        });
        let id = gpui::ElementId::Name(format!("list-item-{}", IndexPath::new(row)).into());
        let position = cx
            .update(|window, _| gpui_base::test_support::find(window, &[], &id))
            .expect("the item is painted")
            .bounds()
            .center();
        cx.simulate_click(position, gpui::Modifiers::default());
        let selected = list.read_with(cx, |list, _| list.selected_index());
        let confirmed = confirmed.borrow().clone();
        (confirmed, selected)
    }

    #[gpui::test]
    fn a_click_selects_and_confirms_the_item(cx: &mut TestAppContext) {
        let ix = IndexPath::new(2);
        assert_eq!(confirmed_by_click(cx, 2), (vec![ix], Some(ix)));
    }

    #[gpui::test]
    fn clicking_a_disabled_item_does_nothing(cx: &mut TestAppContext) {
        assert_eq!(confirmed_by_click(cx, 1), (vec![], None));
    }
}
