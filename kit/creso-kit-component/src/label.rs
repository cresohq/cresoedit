// Modified for creso-kit; see kit/ORIGIN.md.
use std::panic::Location;

use gpui::{
    App, ElementId, InteractiveElement as _, IntoElement, ParentElement, RenderOnce, SharedString,
    StatefulInteractiveElement as _, StyleRefinement, Styled, StyledText, Window, div,
    prelude::FluentBuilder, rems,
};

use gpui_base::{LayoutDirection, LogicalStyledExt as _};
use gpui_base::{TestSupportExt as _, TestTextExt as _};

use crate::{ActiveTheme, StyledExt};

/// A text label element.
///
/// A label is exposed to assistive technology as a `Label` node whose value is
/// its text, so a screen reader can read it. An empty label has no node.
#[derive(IntoElement)]
pub struct Label {
    id: ElementId,
    style: StyleRefinement,
    label: SharedString,
}

impl Label {
    /// Create a new label with the main label.
    ///
    /// The label's id defaults to this call site, which is unique wherever one
    /// line builds one label. See [`Label::id`] for labels built in a loop.
    #[track_caller]
    pub fn new(label: impl Into<SharedString>) -> Self {
        let label: SharedString = label.into();
        Self {
            id: ElementId::CodeLocation(*Location::caller()),
            style: Default::default(),
            label,
        }
    }

    /// Set the label's element id, replacing the default taken from where
    /// [`Label::new`] was called.
    ///
    /// Pass one where a single `Label::new` renders several labels as
    /// siblings, such as in a loop: they share the default id, so assistive
    /// technology gets only the first of them, and GPUI's debug builds panic
    /// on the duplicate while it is connected. The id must be unique among
    /// those siblings. Labels under parents that have their own ids, like the
    /// rows of a `List`, are already distinct.
    #[cfg(any(test, feature = "test-support"))]
    pub fn id(mut self, id: impl Into<ElementId>) -> Self {
        self.id = id.into();
        self
    }
}

impl Styled for Label {
    fn style(&mut self) -> &mut gpui::StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for Label {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let text = self.label;
        // Plain text is not in the accessibility tree, so the label carries it.
        let accessible_text = (!text.is_empty()).then(|| text.clone());

        div()
            .id(self.id)
            .test_support()
            .when_some(accessible_text, |this, text| {
                // A `Label` node is named by its value, not its label.
                this.role(gpui::Role::Label).aria_value(text)
            })
            .line_height(rems(1.25))
            .text_color(cx.theme().foreground)
            // Start-aligned in RTL; LTR keeps the inherited alignment.
            .when(LayoutDirection::global(cx).is_rtl(), |this| {
                this.text_start(cx)
            })
            .refine_style(&self.style)
            .child(StyledText::new(&text))
            .test_text(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(feature = "test-support")]
    #[gpui::test]
    fn records_displayed_text_under_its_identified_parent(cx: &mut gpui::TestAppContext) {
        use gpui::InteractiveElement as _;

        struct Labels;
        impl gpui::Render for Labels {
            fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
                div()
                    .id("box")
                    .child(Label::new("Hello"))
                    .child(Label::new("é🙂 世界"))
                    .child(Label::new(""))
            }
        }
        cx.update(crate::init);
        let (_, cx) = cx.add_window_view(|_, _| Labels);
        // Root starts each frame; this window has none.
        cx.update(|window, cx| {
            gpui_base::test_support::begin_frame(window);
            crate::test_redraw(window, cx)
        });
        cx.update(|window, _| {
            let texts: Vec<_> = gpui_base::test_support::texts(window)
                .iter()
                .map(|text| {
                    assert!(text.path().contains(&"box".into()), "{:?}", text.path());
                    text.text().to_owned()
                })
                .collect();
            assert_eq!(texts, ["Hello", "é🙂 世界", ""]);
        });
    }
}
