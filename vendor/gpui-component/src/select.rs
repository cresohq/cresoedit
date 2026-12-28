use gpui::{App, Hsla, IntoElement, RenderOnce, Styled, Window, prelude::FluentBuilder};

use crate::{Icon, IconName, Sizable, Size};

// MARK: Public re-exports for back-compat

/// Re-exported for backward compatibility. New code should prefer [`SearchableGroup`].
/// Re-exported for backward compatibility. New code should prefer [`SearchableListDelegate`].
pub use crate::searchable_list::SearchableListDelegate as SelectDelegate;
/// Re-exported for backward compatibility. New code should prefer [`SearchableListItem`].
pub use crate::searchable_list::SearchableListItem as SelectItem;
/// Re-exported for backward compatibility. New code should prefer [`SearchableListItemElement`].
/// Re-exported for backward compatibility.

#[derive(IntoElement)]
pub struct Caret {
    size: Size,
    color: Option<Hsla>,
}

impl Caret {
    /// Create a select caret sized for its trigger.
    pub fn new(size: Size) -> Self {
        Self { size, color: None }
    }

    /// Set the caret color.
    pub fn text_color(mut self, color: Hsla) -> Self {
        self.color = Some(color);
        self
    }
}

impl RenderOnce for Caret {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        Icon::new(IconName::ChevronDown)
            .with_size(match self.size {
                Size::XSmall => Size::XSmall,
                Size::Small => Size::Small,
                _ => Size::Medium,
            })
            .when_some(self.color, |this, color| this.text_color(color))
    }
}

// MARK: SelectOptions (builder only — applied to SearchableListState during render)

// MARK: SelectState

// MARK: Tests

#[cfg(test)]
mod tests {
    use gpui::TestAppContext;

    /// A page holding a select under retained views.
    mod retained {}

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
