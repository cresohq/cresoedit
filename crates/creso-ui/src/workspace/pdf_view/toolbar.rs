//! The PDF tab's preview toolbar: Pages panel, zoom, page navigation, page tools, highlight,
//! undo/redo, then the file name and the page indicator.

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::{Disableable as _, IconName, Selectable as _, Sizable as _};
use gpui_kit::{AnyElement, Context, IntoElement, ParentElement as _, Styled as _, div, px, rgb};

use super::edits::{HighlightColor, Turn};
use super::{PdfView, Phase};
use crate::preview_toolbar::{PreviewToolbar, ZoomControls, separator};

impl PdfView {
    pub(super) fn render_toolbar(&mut self, cx: &Context<'_, Self>) -> impl IntoElement {
        let id = self.doc_id.raw();
        let open = self.phase == Phase::Open;
        let page_count = self.edits.pages().len();
        let detail = if open && page_count > 0 {
            format!("Page {} of {page_count}", self.current_page() + 1)
        } else {
            String::new()
        };
        let name = self
            .path
            .file_name()
            .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
        let button = |key: &'static str| Button::new((key, id)).xsmall().ghost();
        let zoom = open.then(|| {
            ZoomControls::new(
                id,
                self.view.zoom,
                crate::actions::shortcut_text("Fit width ({zoom_reset})"),
                cx.listener(|this, _, _, cx| this.zoom_step(false, cx)),
                cx.listener(|this, _, _, cx| this.fit_width(cx)),
                cx.listener(|this, _, _, cx| this.zoom_step(true, cx)),
            )
        });
        let actions = if open {
            self.toolbar_actions(page_count, cx)
        } else {
            Vec::new()
        };
        let pages_toggle = button("pdf-pages")
            .label("Pages")
            .tooltip("Show or hide pages")
            .selected(self.chrome.panel_open)
            .disabled(!open)
            .on_click(cx.listener(|this, _, _, cx| {
                this.chrome.panel_open = !this.chrome.panel_open;
                cx.notify();
            }))
            .into_any_element();
        PreviewToolbar::new(
            ("pdf-toolbar", id),
            self.chrome.toolbar_at_bottom,
            name,
            detail,
        )
        .leading([pages_toggle, separator(cx)])
        .zoom(zoom)
        .actions(actions)
        .render(cx)
    }

    /// Page navigation, page tools, highlight, and undo/redo.
    fn toolbar_actions(&self, page_count: usize, cx: &Context<'_, Self>) -> Vec<AnyElement> {
        let id = self.doc_id.raw();
        let editable = self.editable();
        let button = |key: &'static str| Button::new((key, id)).xsmall().ghost();
        let has_selection = self
            .selection
            .is_some_and(|selection| !selection.is_empty());
        let highlight_action: AnyElement = if self.selected_highlight.is_some() {
            button("pdf-remove-highlight")
                .label("Remove Highlight")
                .disabled(!editable)
                .on_click(cx.listener(|this, _, _, cx| this.delete_selected(cx)))
                .into_any_element()
        } else {
            button("pdf-highlight")
                .label("Highlight")
                .tooltip(crate::actions::shortcut_text(
                    "Highlight the selected text ({key:secondary-shift-h})",
                ))
                .disabled(!editable || !has_selection)
                .on_click(cx.listener(|this, _, _, cx| this.highlight_selection(cx)))
                .into_any_element()
        };
        let color = self.highlight_color;
        let [red, green, blue] = color.rgb();
        let swatch = button("pdf-highlight-color")
            .tooltip(format!("Highlight color: {}", color.label()))
            .child(
                div()
                    .size(px(10.0))
                    .rounded_full()
                    .bg(rgb(u32::from_be_bytes([0, red, green, blue]))),
            )
            .on_click(cx.listener(|this, _, _, cx| {
                let colors = HighlightColor::ALL;
                let next = colors
                    .iter()
                    .position(|candidate| *candidate == this.highlight_color)
                    .map_or(0, |index| (index + 1) % colors.len());
                this.highlight_color = colors.get(next).copied().unwrap_or_default();
                cx.notify();
            }));
        vec![
            div()
                .w(px(52.0))
                .child(Input::new(&self.page_input).xsmall())
                .into_any_element(),
            button("pdf-prev-page")
                .icon(IconName::ChevronUp)
                .tooltip("Previous page")
                .on_click(cx.listener(|this, _, _, cx| {
                    let page = this.current_page().saturating_sub(1);
                    this.go_to_page(page, cx);
                }))
                .into_any_element(),
            button("pdf-next-page")
                .icon(IconName::ChevronDown)
                .tooltip("Next page")
                .on_click(cx.listener(|this, _, _, cx| {
                    let page = this.current_page() + 1;
                    this.go_to_page(page, cx);
                }))
                .into_any_element(),
            separator(cx),
            button("pdf-rotate-left")
                .label("⟲")
                .tooltip("Rotate left")
                .disabled(!editable)
                .on_click(cx.listener(|this, _, _, cx| this.rotate_pages(Turn::Left, cx)))
                .into_any_element(),
            button("pdf-rotate-right")
                .label("⟳")
                .tooltip("Rotate right")
                .disabled(!editable)
                .on_click(cx.listener(|this, _, _, cx| this.rotate_pages(Turn::Right, cx)))
                .into_any_element(),
            button("pdf-delete-page")
                .icon(IconName::Delete)
                .tooltip("Delete page")
                .disabled(!editable || page_count < 2)
                .on_click(cx.listener(|this, _, _, cx| this.delete_pages(cx)))
                .into_any_element(),
            separator(cx),
            highlight_action,
            swatch.into_any_element(),
            separator(cx),
            button("pdf-undo")
                .icon(IconName::Undo)
                .tooltip("Undo")
                .disabled(!editable || !self.edits.can_undo())
                .on_click(cx.listener(|this, _, _, cx| this.undo(cx)))
                .into_any_element(),
            button("pdf-redo")
                .icon(IconName::Redo)
                .tooltip("Redo")
                .disabled(!editable || !self.edits.can_redo())
                .on_click(cx.listener(|this, _, _, cx| this.redo(cx)))
                .into_any_element(),
            separator(cx),
        ]
    }
}
