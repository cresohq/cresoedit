use gpui_kit::component::ActiveTheme;
use gpui_kit::{
    Context, Div, InteractiveElement, ParentElement, StatefulInteractiveElement, Styled, div,
};

use crate::workspace::CresoWorkspace;

impl CresoWorkspace {
    pub(super) fn render_delete_confirm_bar(&self, cx: &Context<'_, Self>) -> Option<Div> {
        if self.modal.pending_delete.is_empty() {
            return None;
        }
        let theme = cx.theme();
        let panel_surface = theme.secondary;
        let danger_surface = theme.danger;
        let danger_text = theme.danger_foreground;
        let body_text = theme.foreground;
        let muted_text = theme.muted_foreground;

        let prompt_label = if self.modal.pending_delete.len() == 1 {
            let name = self
                .modal
                .pending_delete
                .first()
                .and_then(|p| p.file_name())
                .and_then(|n| n.to_str())
                .unwrap_or("Item");
            format!("Permanently delete “{name}”?")
        } else {
            format!(
                "Permanently delete {} items?",
                self.modal.pending_delete.len()
            )
        };

        Some(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .p_2()
                .rounded_md()
                .bg(panel_surface)
                .border_1()
                .border_color(danger_surface)
                .child(div().text_xs().text_color(body_text).child(prompt_label))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .gap_2()
                        .child(
                            div()
                                .id("confirm-delete-entry")
                                .px_2()
                                .py_0p5()
                                .rounded_sm()
                                .bg(danger_surface)
                                .text_xs()
                                .text_color(danger_text)
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.confirm_delete_entries(window, cx);
                                }))
                                .child("Delete"),
                        )
                        .child(
                            div()
                                .id("cancel-delete-entry")
                                .px_2()
                                .py_0p5()
                                .rounded_sm()
                                .text_xs()
                                .text_color(muted_text)
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.modal.pending_delete.clear();
                                    cx.notify();
                                }))
                                .child("Cancel"),
                        ),
                ),
        )
    }
}
