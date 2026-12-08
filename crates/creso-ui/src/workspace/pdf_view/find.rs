//! ⌘F in a PDF tab: the find bar of text tabs, backed by chunked extension searches.

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement as _,
    ParentElement as _, StatefulInteractiveElement as _, Styled as _, Subscription, Window, div,
};

use super::PdfView;
use crate::actions::{CloseFileFind, ToggleSearchMatchCase};
use crate::file_find::{FindRow, render_find_row};

/// The open find bar.
pub(super) struct PdfFind {
    query: Entity<InputState>,
    _subscription: Subscription,
}

impl PdfView {
    pub(super) fn open_find(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let find = self.find.take().unwrap_or_else(|| {
            let query = cx.new(|cx| InputState::new(window, cx).placeholder("Find"));
            let subscription = cx.subscribe_in(
                &query,
                window,
                |this, input, event: &InputEvent, _window, cx| match event {
                    InputEvent::Change => {
                        let query = input.read(cx).value().to_string();
                        let match_case = this.search.match_case();
                        this.start_search_with(&query, match_case);
                        this.pump(cx);
                        cx.notify();
                    }
                    InputEvent::PressEnter { shift, .. } => this.step_search(!shift, cx),
                    _ => {}
                },
            );
            PdfFind {
                query,
                _subscription: subscription,
            }
        });
        find.query.update(cx, |input, cx| {
            input.focus(window, cx);
            input.select_all(window, cx);
        });
        self.find = Some(find);
        cx.notify();
    }

    /// Match case on or off, then search again.
    fn toggle_match_case(&mut self, cx: &mut Context<'_, Self>) {
        let query = self.search.query().to_owned();
        let match_case = !self.search.match_case();
        self.start_search_with(&query, match_case);
        self.pump(cx);
        cx.notify();
    }

    pub(super) fn close_find(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.find = None;
        self.start_search_with("", false);
        self.focus(window, cx);
        cx.notify();
    }

    pub(super) fn render_find(&self, cx: &Context<'_, Self>) -> Option<AnyElement> {
        let find = self.find.as_ref()?;
        let order = self.display_order();
        let id = self.doc_id.raw();
        Some(
            div()
                .id(("pdf-find", id))
                .key_context("FileFind")
                .flex()
                .flex_col()
                .flex_shrink_0()
                .gap_1()
                .p_1()
                .bg(cx.theme().secondary)
                .on_click(|_, _, cx| cx.stop_propagation())
                .on_action(cx.listener(|this, _: &CloseFileFind, window, cx| {
                    this.close_find(window, cx);
                }))
                .on_action(cx.listener(|this, _: &ToggleSearchMatchCase, _, cx| {
                    this.toggle_match_case(cx);
                }))
                .child(render_find_row(
                    FindRow {
                        id,
                        query: find.query.clone(),
                        match_case: self.search.match_case(),
                        label: self.search.label(&order).into(),
                        has_matches: self.search.visible_count(&order) > 0,
                        leading: None,
                        error: None,
                        pattern_toggles: None,
                        on_toggle_case: Box::new(cx.listener(|this, _, _, cx| {
                            this.toggle_match_case(cx);
                        })),
                        on_previous: Box::new(
                            cx.listener(|this, _, _, cx| this.step_search(false, cx)),
                        ),
                        on_next: Box::new(cx.listener(|this, _, _, cx| this.step_search(true, cx))),
                        on_close: Box::new(
                            cx.listener(|this, _, window, cx| this.close_find(window, cx)),
                        ),
                    },
                    cx.theme().danger,
                ))
                .into_any_element(),
        )
    }
}
