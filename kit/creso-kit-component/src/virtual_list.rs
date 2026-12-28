// Modified for creso-kit; see kit/ORIGIN.md.
pub use gpui_base::{VirtualList, VirtualListScrollHandle, v_virtual_list};

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestAppContext;

    #[test]
    fn legacy_handle_is_the_base_type_and_a_scrollbar_handle() {
        fn accepts_base(_: gpui_base::VirtualListScrollHandle) {}
        fn accepts_scrollbar(_: impl crate::scroll::ScrollbarHandle) {}
        fn legacy_list_is_base(value: crate::VirtualList) {
            fn accepts_base(_: gpui_base::VirtualList) {}
            accepts_base(value);
        }

        let handle: crate::VirtualListScrollHandle = VirtualListScrollHandle::new();
        accepts_base(handle.clone());
        accepts_scrollbar(handle);
        let _ = legacy_list_is_base;
    }

    /// The virtual list prepares at most one row of overdraw past the
    /// viewport. When the viewport ends exactly on a row boundary the row at
    /// the boundary is already outside, so it is the overdraw, not a crossing
    /// row that earns another one.
    #[gpui::test]
    fn the_virtual_list_prepares_at_most_one_overdraw_row(cx: &mut TestAppContext) {
        use std::{cell::RefCell, rc::Rc};

        use gpui::{ParentElement as _, Styled as _};

        struct Rows {
            ranges: Rc<RefCell<Vec<std::ops::Range<usize>>>>,
        }

        impl gpui::Render for Rows {
            fn render(
                &mut self,
                _: &mut gpui::Window,
                cx: &mut gpui::Context<Self>,
            ) -> impl gpui::IntoElement {
                let ranges = self.ranges.clone();
                gpui::div()
                    .w(gpui::px(100.))
                    .h(gpui::px(60.))
                    .child(crate::v_virtual_list(
                        cx.entity(),
                        "overdraw-rows",
                        Rc::new(vec![gpui::size(gpui::px(100.), gpui::px(20.)); 20]),
                        move |_, visible_range, _, _| {
                            ranges.borrow_mut().push(visible_range.clone());
                            visible_range
                                .map(|_| gpui::div().w_full().h(gpui::px(20.)))
                                .collect::<Vec<_>>()
                        },
                    ))
            }
        }

        let ranges = Rc::new(RefCell::new(Vec::new()));
        let view_ranges = ranges.clone();
        let (_, cx) = cx.add_window_view(move |_, _| Rows {
            ranges: view_ranges,
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));

        let range = ranges.borrow().last().cloned().expect("the list rendered");
        // A 60px viewport of 20px rows shows three rows; only one more row may
        // be prepared past its end.
        assert!(
            range.len() <= 4,
            "prepared {range:?} for a viewport of three rows"
        );
    }
}
