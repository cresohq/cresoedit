// Modified for creso-kit; see kit/ORIGIN.md.
use crate::common;
use creso_kit::test::{TestQueryExt, TestSupportExt, TestWindowExt};
use creso_kit::{AppContext, Context, Entity, TestAppContext, Window, div, prelude::*, px, size};
use gpui_component::{
    Disableable,
    button::Button,
    input::{Input, InputState, Textarea, TextareaState},
    popover::Popover,
};

struct Controls {
    input: Entity<InputState>,
    clicks: usize,
}
impl Render for Controls {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                Button::new("disabled")
                    .label("Disabled")
                    .disabled(true)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.clicks += 1;
                        cx.notify();
                    })),
            )
            .child(Input::new(&self.input).id("search").w(px(240.)))
            .child(
                Popover::new("popover-host")
                    .trigger(Button::new("open").label("Open"))
                    .content(|_, _, _| {
                        div()
                            .id("popover-content")
                            .test_support()
                            .w(px(120.))
                            .h(px(50.))
                            .child("Details")
                    }),
            )
    }
}

#[creso_kit::test]
fn kit_controls_use_native_events_and_report_state(cx: &mut TestAppContext) {
    cx.update(gpui_component::init);
    let (handle, handle_content) =
        common::open_window(cx, Some(size(px(600.), px(500.))), |window, cx| {
            cx.new(|cx| Controls {
                input: cx.new(|cx| InputState::new(window, cx)),
                clicks: 0,
            })
        });
    cx.update_window(handle.into(), |_, window, cx| {
        window.draw(cx).clear(cx);
        assert_eq!(window.find("disabled").disabled(), Some(true));
        window.click("disabled", cx);
        window.click("search", cx);
        assert_eq!(window.find("search").focused(), Some(true));
        window.input("GPUI 中文 🦀", cx);
        assert_eq!(window.find("search").value(), Some("GPUI 中文 🦀"));
        assert!(window.try_find("popover-content").is_none());
        window.click("open", cx);
        let content = window.find("popover-content");
        assert!(content.visible());
        assert!(content.bounds().top() >= window.find("open").bounds().bottom());
    })
    .unwrap();
    common::update_content(handle, &handle_content, cx, |view, _, _| {
        assert_eq!(view.clicks, 0)
    })
    .unwrap();
}

struct PopoverKeyboard {
    draft: Entity<TextareaState>,
    applied: usize,
}

impl Render for PopoverKeyboard {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let owner = cx.entity().downgrade();
        let draft = self.draft.clone();
        div().size_full().p_4().child(
            Popover::new("keyboard-popover")
                .trigger(Button::new("keyboard-trigger").label("Compose"))
                .content(move |_, _, _| {
                    let owner = owner.clone();
                    div()
                        .id("keyboard-content")
                        .test_support()
                        .w(px(280.))
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(Button::new("keyboard-apply").label("Apply").on_click(
                            move |_, _, cx| {
                                let _ = owner.update(cx, |view, cx| {
                                    view.applied += 1;
                                    cx.notify();
                                });
                            },
                        ))
                        .child(Textarea::new(&draft).aria_label("Draft").h(px(100.)))
                }),
        )
    }
}

#[creso_kit::test]
fn popover_content_keeps_keyboard_activation_and_text_input(cx: &mut TestAppContext) {
    cx.update(creso_kit::init);
    for activation in ["enter", "space"] {
        let (handle, view) =
            common::open_window(cx, Some(size(px(600.), px(500.))), |window, cx| {
                cx.new(|cx| PopoverKeyboard {
                    draft: cx.new(|cx| TextareaState::new(window, cx)),
                    applied: 0,
                })
            });
        cx.update_window(handle.into(), |_, window, cx| {
            window.render_frame(cx);
            window.focus_next(cx);
            window.render_frame(cx);
            assert_eq!(window.find("keyboard-trigger").focused(), Some(true));
            window.press(activation, cx);
            assert!(window.find("keyboard-content").visible());
            window.press("tab", cx);
            assert_eq!(window.find("keyboard-apply").focused(), Some(true));
            window.press(activation, cx);
            assert_eq!(view.read(cx).applied, 1, "{activation} activates the child");
            assert!(window.find("keyboard-content").visible());

            window.press("tab", cx);
            assert_eq!(window.find_by_label("Draft").focused(), Some(true));
            window.input("A", cx);
            window.press("enter", cx);
            window.press("space", cx);
            window.input("B", cx);
            assert_eq!(view.read(cx).draft.read(cx).value(), "A\n B");
            assert!(window.find("keyboard-content").visible());
            // Textarea owns Shift-Tab for outdent; use the traversal primitive.
            window.focus_prev(cx);
            window.render_frame(cx);
            assert_eq!(window.find("keyboard-apply").focused(), Some(true));
            window.press("escape", cx);
            assert!(window.try_find("keyboard-content").is_none());
            assert_eq!(window.find("keyboard-trigger").focused(), Some(true));
            assert_eq!(
                view.read(cx).applied,
                1,
                "dismissal must not activate again"
            );
        })
        .unwrap();
    }
}

struct NamedButton;
impl Render for NamedButton {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Button::new("save")
            .label("Save")
            .accessibility_label("Save this document")
    }
}

#[creso_kit::test]
fn button_reports_accessibility_name_without_claiming_visible_text(cx: &mut TestAppContext) {
    cx.update(gpui_component::init);
    let (handle, _) = common::open_window(cx, None, |_, cx| cx.new(|_| NamedButton));
    cx.update_window(handle.into(), |_, window, cx| {
        window.draw(cx).clear(cx);
        assert_eq!(window.find("save").label(), Some("Save this document"));
    })
    .unwrap();
}
