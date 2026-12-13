//! The hex tab's element tree: toolbar, find and go-to bars, banner, and the byte area.

use std::cell::Cell;
use std::rc::Rc;

use creso_core::hex::{HexSaveTarget, Motion, row_count};
use gpui_kit::base::ElementExt as _;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::{
    Action, AnyElement, Bounds, Context, Div, InteractiveElement as _, IntoElement, MouseButton,
    MouseDownEvent, MouseMoveEvent, ParentElement as _, Pixels, Render, ScrollEvent, SharedString,
    Stateful, Styled as _, Window, div, px,
};

use super::geometry::{self, ROW_HEIGHT, SCROLLBAR_WIDTH};
use super::marks::Marks;
use super::rows::{RowsModel, measure_char_width, render_rows};
use super::status::status_text;
use super::{
    EditMode, Extension, HEX_CONTEXT, HexBackspace, HexDelete, HexDown, HexEnd, HexEscape, HexFind,
    HexGoTo, HexLeft, HexPageDown, HexPageUp, HexRedo, HexRight, HexRowEnd, HexRowStart,
    HexSelectAll, HexSelectDown, HexSelectEnd, HexSelectLeft, HexSelectPageDown, HexSelectPageUp,
    HexSelectRight, HexSelectRowEnd, HexSelectRowStart, HexSelectStart, HexSelectUp, HexStart,
    HexSwitchPane, HexToggleInsert, HexUndo, HexUp, HexView, HexViewEvent, Phase, Tone,
};

/// A mouse drag in the byte area.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Drag {
    /// Extending the selection.
    Select,
    /// Moving the scrollbar.
    Scrollbar,
}

/// Lets action `A` move the cursor by `motion` (selecting with `extend`).
fn on_motion<A: Action>(
    base: Stateful<Div>,
    motion: Motion,
    extend: bool,
    cx: &Context<'_, HexView>,
) -> Stateful<Div> {
    base.on_action(cx.listener(move |this, _: &A, _, cx| this.move_cursor(motion, extend, cx)))
}

impl Render for HexView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        render_span!("HexView");
        if self.phase == Phase::Idle && self.extension == Extension::Ready {
            self.start_open(cx);
        }
        let family = cx.theme().mono_font_family.clone();
        if self
            .char_width
            .as_ref()
            .is_none_or(|(measured, _)| *measured != family)
            && let Some(width) = measure_char_width(window, &family)
        {
            self.char_width = Some((family.clone(), width));
        }
        let focused = self.focus.is_focused(window);
        let body = self.render_body(&family, focused, cx);
        div()
            .id(("hex-view", self.doc_id.raw()))
            // ⌘F is also bound globally to Find in File, which wins over the view's own binding.
            // On the root, it also covers ⌘F typed in the view's find or filter field.
            .on_action(cx.listener(|this, _: &gpui_kit::component::input::Search, window, cx| {
                this.open_find(window, cx);
            }))
            .flex()
            .flex_col()
            .size_full()
            .min_h(px(0.0))
            .bg(cx.theme().background)
            .child(self.render_toolbar(cx))
            .children(self.render_find(cx))
            .children(self.render_goto(cx))
            .children(self.render_banner(cx))
            .child(body)
    }
}

impl HexView {
    fn render_body(
        &mut self,
        family: &SharedString,
        focused: bool,
        cx: &Context<'_, Self>,
    ) -> AnyElement {
        let base = div()
            .id(("hex-bytes", self.doc_id.raw()))
            .key_context(HEX_CONTEXT)
            .track_focus(&self.focus)
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.0))
            .overflow_hidden();
        let content = match (&self.phase, self.extension) {
            (Phase::Open, _) => return self.render_bytes(base, family, focused, cx),
            (Phase::Failed(message), _) => self.render_failure(message.clone(), cx),
            (_, Extension::Missing) => self.render_missing_extension(cx),
            _ => message("Opening…", cx),
        };
        base.child(content).into_any_element()
    }

    fn render_bytes(
        &mut self,
        base: gpui_kit::Stateful<gpui_kit::Div>,
        family: &SharedString,
        focused: bool,
        cx: &Context<'_, Self>,
    ) -> AnyElement {
        let bytes = self.visible_bytes(cx);
        let Some(buffer) = self.buffer.as_ref() else {
            return base.into_any_element();
        };
        let len = buffer.len();
        let revision = buffer.revision();
        let model = RowsModel {
            len,
            top_row: self.top_row,
            rows: self.visible_rows().saturating_add(1),
            bytes: bytes.as_deref(),
            marks: Marks {
                cursor: self.cursor,
                selection: self.cursor.selection(len),
                found: self.find.current_match(revision),
            },
            focused,
        };
        let rows = render_rows(&model, family, cx);
        let track = self.viewport[3];
        let scrollbar =
            geometry::thumb(self.top_row, len, self.visible_rows(), track).map(|(top, height)| {
                div()
                    .absolute()
                    .right(px(2.0))
                    .top(px(top))
                    .w(px(6.0))
                    .h(px(height))
                    .rounded_full()
                    .bg(cx.theme().muted_foreground.opacity(0.35))
            });
        let measured = Rc::new(Cell::new(self.viewport));
        let weak = cx.entity().downgrade();
        Self::with_actions(base, cx)
            .on_key_down(cx.listener(Self::on_key_down))
            .on_scroll(cx.listener(Self::on_scroll))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.drag = None),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.drag = None),
            )
            .pt(px(4.0))
            .children(rows)
            .children(scrollbar)
            .on_prepaint(move |bounds: Bounds<Pixels>, _, cx| {
                let next = [
                    f32::from(bounds.origin.x),
                    f32::from(bounds.origin.y),
                    f32::from(bounds.size.width),
                    f32::from(bounds.size.height),
                ];
                if !geometry::same_viewport(measured.get(), next) {
                    measured.set(next);
                    // A notify while the window draws is dropped with the frame's dirty
                    // views; update the view after the frame instead.
                    cx.defer(move |cx| {
                        let _ = weak.update(cx, |view, cx| view.set_viewport(next, cx));
                    });
                }
            })
            .into_any_element()
    }

    /// The keyboard actions of the byte area.
    fn with_actions(base: Stateful<Div>, cx: &Context<'_, Self>) -> Stateful<Div> {
        let base = on_motion::<HexLeft>(base, Motion::Left, false, cx);
        let base = on_motion::<HexRight>(base, Motion::Right, false, cx);
        let base = on_motion::<HexUp>(base, Motion::Up, false, cx);
        let base = on_motion::<HexDown>(base, Motion::Down, false, cx);
        let base = on_motion::<HexSelectLeft>(base, Motion::Left, true, cx);
        let base = on_motion::<HexSelectRight>(base, Motion::Right, true, cx);
        let base = on_motion::<HexSelectUp>(base, Motion::Up, true, cx);
        let base = on_motion::<HexSelectDown>(base, Motion::Down, true, cx);
        let base = on_motion::<HexPageUp>(base, Motion::PageUp(0), false, cx);
        let base = on_motion::<HexPageDown>(base, Motion::PageDown(0), false, cx);
        let base = on_motion::<HexSelectPageUp>(base, Motion::PageUp(0), true, cx);
        let base = on_motion::<HexSelectPageDown>(base, Motion::PageDown(0), true, cx);
        let base = on_motion::<HexRowStart>(base, Motion::RowStart, false, cx);
        let base = on_motion::<HexRowEnd>(base, Motion::RowEnd, false, cx);
        let base = on_motion::<HexSelectRowStart>(base, Motion::RowStart, true, cx);
        let base = on_motion::<HexSelectRowEnd>(base, Motion::RowEnd, true, cx);
        let base = on_motion::<HexStart>(base, Motion::Start, false, cx);
        let base = on_motion::<HexEnd>(base, Motion::End, false, cx);
        let base = on_motion::<HexSelectStart>(base, Motion::Start, true, cx);
        let base = on_motion::<HexSelectEnd>(base, Motion::End, true, cx);
        base.on_action(cx.listener(|this, _: &HexSelectAll, _, cx| this.select_all(cx)))
            .on_action(cx.listener(|this, _: &HexSwitchPane, _, cx| this.switch_pane(cx)))
            .on_action(cx.listener(|this, _: &HexBackspace, _, cx| this.delete(false, cx)))
            .on_action(cx.listener(|this, _: &HexDelete, _, cx| this.delete(true, cx)))
            .on_action(cx.listener(|this, _: &HexUndo, _, cx| this.undo(cx)))
            .on_action(cx.listener(|this, _: &HexRedo, _, cx| this.redo(cx)))
            .on_action(cx.listener(|this, _: &HexFind, window, cx| this.open_find(window, cx)))
            .on_action(cx.listener(|this, _: &HexGoTo, window, cx| this.open_goto(window, cx)))
            .on_action(cx.listener(|this, _: &HexToggleInsert, _, cx| this.toggle_insert(cx)))
            .on_action(cx.listener(|this, _: &HexEscape, _, cx| {
                if this.cursor.anchor.take().is_some() {
                    cx.notify();
                }
            }))
    }

    fn set_viewport(&mut self, viewport: [f32; 4], cx: &mut Context<'_, Self>) {
        if geometry::same_viewport(self.viewport, viewport) {
            return;
        }
        self.viewport = viewport;
        let len = self
            .buffer
            .as_ref()
            .map_or(0, creso_core::hex::HexBuffer::len);
        self.top_row = self
            .top_row
            .min(geometry::max_top_row(len, self.visible_rows()));
        cx.notify();
    }

    fn max_top_row(&self) -> u64 {
        let len = self
            .buffer
            .as_ref()
            .map_or(0, creso_core::hex::HexBuffer::len);
        geometry::max_top_row(len, self.visible_rows())
    }

    fn on_scroll(&mut self, event: &ScrollEvent, _: &mut Window, cx: &mut Context<'_, Self>) {
        let delta = f32::from(event.delta.pixel_delta(px(ROW_HEIGHT)).y);
        let max = self.max_top_row();
        let next = geometry::scrolled(self.top_row, -delta, &mut self.scroll_remainder, max);
        if next != self.top_row {
            self.top_row = next;
            cx.notify();
        }
        cx.stop_propagation();
    }

    /// The point relative to the byte area's top-left corner (below the top padding).
    fn local(&self, position: gpui_kit::Point<Pixels>) -> (f32, f32) {
        (
            f32::from(position.x) - self.viewport[0],
            f32::from(position.y) - self.viewport[1] - 4.0,
        )
    }

    fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.focus.focus(window, cx);
        let (x, y) = self.local(event.position);
        if x >= self.viewport[2] - SCROLLBAR_WIDTH
            && row_count(self.len_or_zero()) > self.visible_rows()
        {
            self.drag = Some(Drag::Scrollbar);
            self.scroll_to_track(y, cx);
            return;
        }
        self.drag = Some(Drag::Select);
        self.select_at(x, y, event.modifiers.shift, cx);
    }

    fn on_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        _: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if event.pressed_button != Some(MouseButton::Left) {
            return;
        }
        let (x, y) = self.local(event.position);
        match self.drag {
            Some(Drag::Scrollbar) => self.scroll_to_track(y, cx),
            Some(Drag::Select) => self.select_at(x, y.clamp(0.0, self.viewport[3] - 1.0), true, cx),
            None => {}
        }
    }

    fn len_or_zero(&self) -> u64 {
        self.buffer
            .as_ref()
            .map_or(0, creso_core::hex::HexBuffer::len)
    }

    fn scroll_to_track(&mut self, y: f32, cx: &mut Context<'_, Self>) {
        let next =
            geometry::top_for_track(y, self.viewport[3], self.len_or_zero(), self.visible_rows());
        if next != self.top_row {
            self.top_row = next;
            cx.notify();
        }
    }

    fn select_at(&mut self, x: f32, y: f32, extend: bool, cx: &mut Context<'_, Self>) {
        let Some((_, char_width)) = self.char_width.clone() else {
            return;
        };
        let (offset, pane, low) =
            geometry::byte_at(x, y, char_width, self.top_row, self.len_or_zero());
        let before = self.cursor;
        self.cursor.move_to(offset, extend);
        self.cursor.pane = pane;
        self.cursor.low_nibble = low && !extend;
        if self.cursor != before {
            cx.notify();
        }
    }

    fn render_toolbar(&self, cx: &Context<'_, Self>) -> AnyElement {
        let theme = cx.theme();
        let id = self.doc_id.raw();
        let len = self.len_or_zero();
        let status = self
            .buffer
            .as_ref()
            .map_or_else(String::new, |_| status_text(&self.cursor, len));
        div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap_1()
            .px_2()
            .py_1()
            .border_b_1()
            .border_color(theme.border)
            .child(
                Button::new(("hex-goto", id))
                    .xsmall()
                    .ghost()
                    .label("Go to Offset…")
                    .on_click(cx.listener(|this, _, window, cx| this.open_goto(window, cx))),
            )
            .child(
                Button::new(("hex-find", id))
                    .xsmall()
                    .ghost()
                    .label("Find…")
                    .on_click(cx.listener(|this, _, window, cx| this.open_find(window, cx))),
            )
            .child(
                Button::new(("hex-mode", id))
                    .xsmall()
                    .ghost()
                    .label(if self.mode == EditMode::Insert {
                        "Insert"
                    } else {
                        "Overwrite"
                    })
                    .tooltip("Typing overwrites bytes or inserts new ones (Insert key)")
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_insert(cx))),
            )
            .child(div().flex_1())
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(status),
            )
            .into_any_element()
    }

    fn render_find(&self, cx: &Context<'_, Self>) -> Option<AnyElement> {
        let bar = self.find.find.as_ref()?;
        let id = self.doc_id.raw();
        let revision = self
            .buffer
            .as_ref()
            .map_or(0, creso_core::hex::HexBuffer::revision);
        let has_query = !bar.input.read(cx).value().is_empty();
        let mode = Button::new(("hex-find-mode", id))
            .xsmall()
            .ghost()
            .label(if self.find.text_mode { "Text" } else { "Hex" })
            .tooltip("Search hex bytes or text")
            .on_click(cx.listener(|this, _, _, cx| this.toggle_text_mode(cx)));
        Some(
            div()
                .id(("hex-find-bar", id))
                .key_context("FileFind")
                .flex_shrink_0()
                .p_1()
                .bg(cx.theme().secondary)
                .on_action(
                    cx.listener(|this, _: &crate::actions::CloseFileFind, window, cx| {
                        this.close_find(window, cx);
                    }),
                )
                // Escape in the field arrives as the global `DismissModal`; take it before the
                // workspace does.
                .on_action(
                    cx.listener(|this, _: &crate::actions::DismissModal, window, cx| {
                        this.close_find(window, cx);
                    }),
                )
                .on_action(
                    cx.listener(|this, _: &crate::actions::ToggleSearchMatchCase, _, cx| {
                        this.toggle_match_case(cx);
                    }),
                )
                .child(crate::file_find::render_find_row(
                    crate::file_find::FindRow {
                        id,
                        query: bar.input.clone(),
                        match_case: self.find.match_case,
                        label: self.find.label(revision),
                        has_matches: has_query,
                        leading: Some(mode.into_any_element()),
                        error: None,
                        pattern_toggles: None,
                        on_toggle_case: Box::new(
                            cx.listener(|this, _, _, cx| this.toggle_match_case(cx)),
                        ),
                        on_previous: Box::new(
                            cx.listener(|this, _, _, cx| this.search(false, false, cx)),
                        ),
                        on_next: Box::new(
                            cx.listener(|this, _, _, cx| this.search(true, false, cx)),
                        ),
                        on_close: Box::new(
                            cx.listener(|this, _, window, cx| this.close_find(window, cx)),
                        ),
                    },
                    cx.theme().danger,
                ))
                .into_any_element(),
        )
    }

    fn render_goto(&self, cx: &Context<'_, Self>) -> Option<AnyElement> {
        let bar = self.find.goto.as_ref()?;
        let theme = cx.theme();
        Some(
            div()
                .id(("hex-goto-bar", self.doc_id.raw()))
                .key_context("FileFind")
                .flex()
                .flex_shrink_0()
                .items_center()
                .gap_2()
                .p_1()
                .bg(theme.secondary)
                .on_action(
                    cx.listener(|this, _: &crate::actions::CloseFileFind, window, cx| {
                        this.close_find(window, cx);
                    }),
                )
                // Escape in the field arrives as the global `DismissModal`; take it before the
                // workspace does.
                .on_action(
                    cx.listener(|this, _: &crate::actions::DismissModal, window, cx| {
                        this.close_find(window, cx);
                    }),
                )
                .child(div().w(px(320.0)).child(Input::new(&bar.input).small()))
                .children(
                    self.find
                        .message
                        .clone()
                        .map(|text| div().text_xs().text_color(theme.danger).child(text)),
                )
                .into_any_element(),
        )
    }

    fn render_banner(&self, cx: &Context<'_, Self>) -> Option<AnyElement> {
        let banner = self.banner.as_ref()?;
        let theme = cx.theme();
        let id = self.doc_id.raw();
        let dirty = self.is_dirty();
        let color = if banner.tone == Tone::Error {
            theme.danger
        } else {
            theme.muted_foreground
        };
        Some(
            div()
                .flex()
                .flex_shrink_0()
                .items_center()
                .gap_2()
                .px_2()
                .py_1()
                .text_xs()
                .text_color(color)
                .bg(theme.secondary)
                .border_b_1()
                .border_color(theme.border)
                .child(div().flex_1().child(banner.message.clone()))
                .children(banner.offer_overwrite.then(|| {
                    Button::new(("hex-overwrite", id))
                        .xsmall()
                        .label("Overwrite")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.save(HexSaveTarget::InPlace { overwrite: true }, false, cx);
                        }))
                }))
                .children(banner.offer_save_as.then(|| {
                    Button::new(("hex-save-as", id))
                        .xsmall()
                        .label("Save As…")
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(HexViewEvent::RequestSaveAs)))
                }))
                .children(banner.offer_reload.then(|| {
                    Button::new(("hex-reload", id))
                        .xsmall()
                        .label(if dirty {
                            "Reload and Discard Edits"
                        } else {
                            "Reload"
                        })
                        .on_click(cx.listener(|this, _, _, cx| this.discard_and_reload(cx)))
                }))
                .children((!self.saving).then(|| {
                    Button::new(("hex-banner-close", id))
                        .xsmall()
                        .ghost()
                        .label("Dismiss")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.banner = None;
                            cx.notify();
                        }))
                }))
                .into_any_element(),
        )
    }

    fn render_failure(&self, text: String, cx: &Context<'_, Self>) -> AnyElement {
        centered(cx)
            .child(div().max_w(px(480.0)).child(text))
            .child(
                Button::new(("hex-retry", self.doc_id.raw()))
                    .small()
                    .label("Try Again")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.phase = Phase::Idle;
                        cx.notify();
                    })),
            )
            .into_any_element()
    }

    fn render_missing_extension(&self, cx: &Context<'_, Self>) -> AnyElement {
        centered(cx)
            .child(
                "Install or turn on the Hex Editor extension to view and edit this file's bytes.",
            )
            .child(
                Button::new(("hex-install", self.doc_id.raw()))
                    .small()
                    .primary()
                    .label("Open Extensions")
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(HexViewEvent::OpenExtensions))),
            )
            .into_any_element()
    }
}

fn centered(cx: &Context<'_, HexView>) -> gpui_kit::Div {
    div()
        .flex()
        .flex_col()
        .flex_1()
        .gap_2()
        .items_center()
        .justify_center()
        .text_sm()
        .text_color(cx.theme().muted_foreground)
}

fn message(text: &'static str, cx: &Context<'_, HexView>) -> AnyElement {
    centered(cx).child(text).into_any_element()
}
