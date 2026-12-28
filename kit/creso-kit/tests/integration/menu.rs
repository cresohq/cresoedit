// Modified for creso-kit; see kit/ORIGIN.md.
#![cfg_attr(
    any(target_os = "macos", target_os = "windows"),
    allow(unused_imports, reason = "the tests of drawn menus run only on Linux")
)]

use crate::{common, menu_items::MenuItems as _};
use creso_kit::component::{
    button::Button,
    input::{Copy, Input, InputState, SelectAll, Textarea, TextareaState},
    menu::{DropdownMenu, PopupMenu, PopupMenuItem},
    native_menu::NativeMenu,
};
use creso_kit::test::{TestAppContextExt, TestSupportExt, TestWindowExt};
use creso_kit::{
    AnyWindowHandle, AppContext, Context, Entity, Focusable as _, InputEvent, KeyDownEvent,
    KeyUpEvent, Keystroke, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels,
    Point, ScrollDelta, TestAppContext, Window, actions, div, point, prelude::*, px, size,
};
use std::time::Duration;

actions!(menu_test, [Save, Unavailable]);

struct Commands {
    saved: bool,
    focus: creso_kit::FocusHandle,
}
impl Render for Commands {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("workspace")
            .test_support()
            .track_focus(&self.focus)
            .size_full()
            .p_4()
            .on_action(cx.listener(|this, _: &Save, _, cx| {
                this.saved = true;
                cx.notify();
            }))
            .on_action(|_: &Unavailable, _, _| panic!("disabled command dispatched"))
            .child(
                Button::new("commands")
                    .label("Commands")
                    .dropdown_menu(|menu, window, cx| {
                        menu.menu_with_disabled("Unavailable", Box::new(Unavailable), true)
                            .menu("Save", Box::new(Save))
                            .submenu("More", window, cx, |menu, _, _| {
                                menu.menu("Save copy", Box::new(Save))
                            })
                            .item(
                                PopupMenuItem::submenu(
                                    "Unavailable submenu",
                                    PopupMenu::build(window, cx, |menu, _, _| {
                                        menu.menu("Unavailable", Box::new(Unavailable))
                                    }),
                                )
                                .disabled(true),
                            )
                            .submenu("More commands", window, cx, |menu, _, _| {
                                menu.menu_with_disabled("Unavailable", Box::new(Unavailable), true)
                                    .menu("Save copy", Box::new(Save))
                            })
                    }),
            )
            .child(div().id("result").test_support().child(if self.saved {
                div().id("saved").test_support().child("Saved")
            } else {
                div().id("unsaved").test_support().child("Unsaved")
            }))
    }
}
#[creso_kit::test]
async fn menu_skips_disabled_commands_confirms_and_restores_focus(cx: &mut TestAppContext) {
    cx.update(creso_kit::init);
    let (handle, _) = common::open_window(cx, Some(size(px(640.), px(480.))), |window, cx| {
        let view = cx.new(|cx| Commands {
            saved: false,
            focus: cx.focus_handle(),
        });
        view.read(cx).focus.clone().focus(window, cx);
        view
    });
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("commands", cx);
        assert_eq!(window.find("popup-menu").focused(), Some(true));
        window.within("popup-menu").click(0usize, cx);
        assert!(window.find("unsaved").visible());
        window.within("popup-menu").press("down", cx);
        assert_eq!(
            window.within("popup-menu").find(1usize).selected(),
            Some(true)
        );
        window.within("popup-menu").press("enter", cx);
    })
    .unwrap();
    cx.wait_for(handle.into(), Duration::from_secs(1), |window, _| {
        window.try_find("popup-menu").is_none() && window.try_find("saved").is_some()
    })
    .await;
    cx.update_window(handle.into(), |_, window, cx| {
        assert_eq!(window.find("workspace").focused(), Some(true));
        window.click("commands", cx);
        window.press("escape", cx);
    })
    .unwrap();
    cx.wait_for(handle.into(), Duration::from_secs(1), |window, _| {
        window.try_find("popup-menu").is_none()
    })
    .await;
}

struct Placement;
impl Render for Placement {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .child(
                Button::new("placement")
                    .label("Placement")
                    .dropdown_menu(|menu, _, _| {
                        menu.menu_with_check("Left", true, Box::new(Save))
                            .menu_with_check("Right", false, Box::new(Save))
                            .separator()
                            .menu("Reset", Box::new(Save))
                    }),
            )
    }
}

/// The check a menu draws beside an item is its state for assistive
/// technology too, so a screen reader can say which option is chosen. An
/// unchecked option reads as a plain command, which has no check state.
#[creso_kit::test]
fn a_checked_menu_item_reports_its_check(cx: &mut TestAppContext) {
    cx.update(creso_kit::init);
    let (handle, _) = common::open_window(cx, Some(size(px(640.), px(480.))), |_, cx| {
        cx.new(|_| Placement)
    });
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("placement", cx);
        let menu = window.within("popup-menu");
        assert_eq!(menu.find(0usize).checked(), Some(true));
        assert_eq!(menu.find(1usize).checked(), None);
        assert_eq!(menu.find(3usize).checked(), None);
    })
    .unwrap();
}

#[creso_kit::test]
fn activating_a_submenu_enters_it_without_dismissing_its_parent(cx: &mut TestAppContext) {
    cx.update(creso_kit::init);
    for keyboard in [false, true] {
        let (handle, commands) =
            common::open_window(cx, Some(size(px(640.), px(480.))), |window, cx| {
                let view = cx.new(|cx| Commands {
                    saved: false,
                    focus: cx.focus_handle(),
                });
                view.read(cx).focus.clone().focus(window, cx);
                view
            });
        cx.update_window(handle.into(), |_, window, cx| {
            window.render_frame(cx);
            window.click("commands", cx);
            if keyboard {
                let mut menu = window.within("popup-menu");
                menu.press("down", cx);
                menu.press("down", cx);
                assert_eq!(menu.find(2usize).selected(), Some(true));
                menu.press("enter", cx);
            } else {
                window.within("popup-menu").click(2usize, cx);
            }
            assert_eq!(
                window.within("submenu").find("popup-menu").focused(),
                Some(true)
            );
            assert_eq!(window.within("submenu").find(0usize).selected(), Some(true));
            assert_eq!(window.find_all("popup-menu").len(), 2);
            assert!(!commands.read(cx).saved);
        })
        .unwrap();
        press_menu_key(handle.into(), "enter", cx);
        cx.update_window(handle.into(), |_, window, cx| {
            window.render_frame(cx);
            assert!(commands.read(cx).saved);
            assert!(window.try_find("popup-menu").is_none());
            assert_eq!(window.find("workspace").focused(), Some(true));

            // A disabled submenu neither opens on hover nor on Enter.
            window.click("commands", cx);
            window.within("popup-menu").hover(3usize, cx);
            window.press("enter", cx);
            assert_eq!(window.find_all("popup-menu").len(), 1);
            assert!(window.try_find("submenu").is_none());
            assert_eq!(window.find("popup-menu").focused(), Some(true));
        })
        .unwrap();
        press_menu_key(handle.into(), "escape", cx);
        cx.update_window(handle.into(), |_, window, cx| {
            window.render_frame(cx);
            assert!(window.try_find("popup-menu").is_none());
            assert_eq!(window.find("workspace").focused(), Some(true));
        })
        .unwrap();
    }
}

#[creso_kit::test]
fn submenu_activation_skips_disabled_items(cx: &mut TestAppContext) {
    cx.update(creso_kit::init);
    let (handle, commands) =
        common::open_window(cx, Some(size(px(640.), px(480.))), |window, cx| {
            let view = cx.new(|cx| Commands {
                saved: false,
                focus: cx.focus_handle(),
            });
            view.read(cx).focus.clone().focus(window, cx);
            view
        });
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("commands", cx);
        // Hover does not select a disabled row, and Enter executes nothing.
        window.within("popup-menu").hover(0usize, cx);
        assert_eq!(
            window.within("popup-menu").find(0usize).selected(),
            Some(false)
        );
        window.press("enter", cx);
        assert!(window.try_find("popup-menu").is_some());
        assert!(!commands.read(cx).saved);
        window.within("popup-menu").click(4usize, cx);
        assert_eq!(window.within("submenu").find(1usize).selected(), Some(true));
        // Pointing at a disabled row drops the selection the submenu opened
        // with, so Enter cannot run "Save copy" from under another row.
        window.within("submenu").hover(0usize, cx);
        assert_eq!(
            window.within("submenu").find(0usize).selected(),
            Some(false)
        );
        assert_eq!(
            window.within("submenu").find(1usize).selected(),
            Some(false)
        );
        window.press("enter", cx);
        assert_eq!(window.find_all("popup-menu").len(), 2);
        assert!(!commands.read(cx).saved);
    })
    .unwrap();
}

#[creso_kit::test]
async fn hovering_submenu_opens_and_clicking_item_dismisses_the_chain(cx: &mut TestAppContext) {
    cx.update(creso_kit::init);
    let (handle, _) = common::open_window(cx, Some(size(px(640.), px(480.))), |window, cx| {
        let view = cx.new(|cx| Commands {
            saved: false,
            focus: cx.focus_handle(),
        });
        view.read(cx).focus.clone().focus(window, cx);
        view
    });
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("commands", cx);
        let mut menu = window.within("popup-menu");
        menu.hover(2usize, cx);
        assert_eq!(menu.find(2usize).selected(), Some(true));
    })
    .unwrap();
    // Submenus already own a native "submenu" identity scope.
    cx.wait_for(handle.into(), Duration::from_secs(1), |window, _| {
        window.try_find("submenu").is_some()
    })
    .await;
    cx.update_window(handle.into(), |_, window, cx| {
        assert_eq!(
            window.within("submenu").find(0usize).label(),
            Some("Save copy")
        );
        window.within("submenu").click(0usize, cx);
    })
    .unwrap();
    cx.wait_for(handle.into(), Duration::from_secs(1), |window, _| {
        window.try_find("saved").is_some()
    })
    .await;
    cx.update_window(handle.into(), |_, window, _| {
        assert!(window.try_find("submenu").is_none());
        assert!(window.try_find("popup-menu").is_none());
    })
    .unwrap();
}

/// A scrollable menu whose only submenu item is the last of 31 rows, so it
/// starts scrolled out of the 160px viewport.
struct ScrollableCommands {
    focus: creso_kit::FocusHandle,
}
impl Render for ScrollableCommands {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("workspace")
            .test_support()
            .track_focus(&self.focus)
            .size_full()
            .p_4()
            .child(
                Button::new("commands")
                    .label("Commands")
                    .dropdown_menu(|menu, window, cx| {
                        (0..30)
                            .fold(menu.scrollable(true), |menu, ix| {
                                menu.menu(format!("Item {ix}"), Box::new(Save))
                            })
                            .submenu("More", window, cx, |menu, _, _| {
                                menu.menu("Save copy", Box::new(Save))
                            })
                    }),
            )
    }
}

/// The submenu is painted as a deferred draw outside the items container, so
/// the container's `overflow_y_scroll` clip must not hide it and its items
/// must still be hit-testable.
#[creso_kit::test]
async fn submenu_opens_unclipped_from_a_scrollable_menu(cx: &mut TestAppContext) {
    cx.update(creso_kit::init);
    let (handle, _) = common::open_window(cx, Some(size(px(640.), px(480.))), |window, cx| {
        let view = cx.new(|cx| ScrollableCommands {
            focus: cx.focus_handle(),
        });
        view.read(cx).focus.clone().focus(window, cx);
        view
    });
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("commands", cx);
        let mut menu = window.within("popup-menu");
        // `up` wraps to the last item and scrolls it into view, where the
        // pointer can reach it.
        menu.press("up", cx);
        assert!(menu.find(30usize).visible(), "{:?}", menu.find(30usize));
        menu.hover(30usize, cx);
        assert_eq!(menu.find(30usize).selected(), Some(true));
    })
    .unwrap();
    cx.wait_for(handle.into(), Duration::from_secs(1), |window, _| {
        window.try_find("submenu").is_some()
    })
    .await;
    cx.update_window(handle.into(), |_, window, cx| {
        let submenu = window.find("submenu");
        let viewport = creso_kit::Bounds::new(Default::default(), window.viewport_size());
        assert!(submenu.visible(), "submenu is clipped: {submenu:?}");
        assert!(
            viewport.contains(&submenu.bounds().origin)
                && viewport.contains(&submenu.bounds().bottom_right()),
            "submenu {:?} is outside the window {viewport:?}",
            submenu.bounds()
        );
        let mut submenu = window.within("submenu");
        assert_eq!(submenu.find(0usize).label(), Some("Save copy"));
        submenu.click(0usize, cx);
    })
    .unwrap();
    cx.wait_for(handle.into(), Duration::from_secs(1), |window, _| {
        window.try_find("popup-menu").is_none()
    })
    .await;
}

/// 48 options in a menu that shows about five at a time, like a time picker,
/// with `checked` as the current one.
struct ScrollableOptions {
    checked: Option<usize>,
}
impl Render for ScrollableOptions {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let checked = self.checked;
        div()
            .size_full()
            .p_4()
            .child(
                Button::new("options")
                    .label("Options")
                    .dropdown_menu(move |menu, _, _| {
                        (0..48).fold(menu.scrollable(true), |menu, ix| {
                            menu.menu_with_check(
                                format!("Option {ix}"),
                                checked == Some(ix),
                                Box::new(Save),
                            )
                        })
                    }),
            )
    }
}

fn open_scrollable_options(checked: Option<usize>, cx: &mut TestAppContext) -> AnyWindowHandle {
    let (handle, _) = common::open_window(cx, Some(size(px(640.), px(480.))), |_, cx| {
        cx.new(|_| ScrollableOptions { checked })
    });
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("options", cx);
    })
    .unwrap();
    handle.into()
}

/// How far the item `ix` of the open menu sits below the top of the menu.
fn menu_item_top(window: &mut Window, ix: usize) -> Pixels {
    let menu_top = window.find("popup-menu").bounds().top();
    window.within("popup-menu").find(ix).bounds().top() - menu_top
}

/// A scrollable menu opens scrolled so its checked item is the first one in
/// view, as a native picker opens on its current value, and leaves scrolling
/// to the user after that. A menu with nothing checked opens on its first item.
#[creso_kit::test]
fn a_scrollable_menu_opens_on_its_checked_item(cx: &mut TestAppContext) {
    cx.update(creso_kit::init);

    let handle = open_scrollable_options(None, cx);
    let first_item_top = cx
        .update_window(handle, |_, window, cx| {
            let top = menu_item_top(window, 0);
            window.render_frame(cx);
            window.render_frame(cx);
            assert!(window.within("popup-menu").find(0usize).visible());
            assert_eq!(menu_item_top(window, 0), top);
            top
        })
        .unwrap();

    let handle = open_scrollable_options(Some(30), cx);
    cx.update_window(handle, |_, window, cx| {
        // The items are measured on the menu's first frame, and it scrolls on
        // the next one.
        window.render_frame(cx);
        let menu = window.within("popup-menu");
        assert!(menu.find(30usize).visible(), "{:?}", menu.find(30usize));
        assert!(!menu.find(0usize).visible());
        assert_eq!(menu_item_top(window, 30), first_item_top);

        // It does not scroll back once the user scrolls it.
        window.within("popup-menu").scroll(
            30usize,
            ScrollDelta::Pixels(point(px(0.), px(60.))),
            cx,
        );
        window.render_frame(cx);
        assert_eq!(menu_item_top(window, 30), first_item_top + px(60.));
    })
    .unwrap();
}

/// An input whose right click opens a menu drawn by the kit; macOS and Windows
/// show the system's own menu there.
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
struct ContextMenuInputs {
    source: Entity<TextareaState>,
    other: Entity<InputState>,
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
impl Render for ContextMenuInputs {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let source = self.source.clone();
        div()
            .size_full()
            .p_4()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                div()
                    .id("source-menu")
                    .w(px(320.))
                    .child(Textarea::new(&self.source).h(px(120.)))
                    .capture_any_mouse_down(move |event, window, cx| {
                        if event.button != MouseButton::Right {
                            return;
                        }
                        cx.stop_propagation();
                        source.focus_handle(cx).focus(window, cx);
                        NativeMenu::new()
                            .menu("Copy", Box::new(Copy))
                            .submenu(
                                "More",
                                NativeMenu::new()
                                    .menu("Copy", Box::new(Copy))
                                    .menu("Select all", Box::new(SelectAll)),
                            )
                            .show(event.position, window, cx);
                    }),
            )
            .child(Input::new(&self.other).id("other-input").w(px(320.)))
    }
}

fn press_menu_key(handle: AnyWindowHandle, key: &str, cx: &mut TestAppContext) {
    let keystroke = cx.update(|cx| Keystroke::parse_with_os(key, cx.platform_info().os).unwrap());
    cx.update_window(handle, |_, window, cx| {
        window.dispatch_event(
            KeyDownEvent {
                keystroke: keystroke.clone(),
                is_held: false,
                prefer_character_input: false,
            }
            .to_platform_input(),
            cx,
        );
    })
    .unwrap();
    // Native key-down and key-up arrive in separate app updates. Process the
    // dismissal subscription before key-up can redraw and refocus the menu.
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        window.dispatch_event(KeyUpEvent { keystroke }.to_platform_input(), cx);
    })
    .unwrap();
    cx.run_until_parked();
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
#[creso_kit::test]
fn submenu_select_all_uses_the_parent_input_action_target(cx: &mut TestAppContext) {
    cx.update(creso_kit::init);
    let (handle, inputs) = common::open_window(cx, Some(size(px(640.), px(480.))), |window, cx| {
        cx.new(|cx| ContextMenuInputs {
            source: cx.new(|cx| TextareaState::new(window, cx)),
            other: cx.new(|cx| InputState::new(window, cx)),
        })
    });
    let (source, other) = inputs.read_with(cx, |inputs, _| {
        (inputs.source.clone(), inputs.other.clone())
    });
    let source_id = ("input", source.entity_id());
    cx.update_window(handle.into(), |_, window, cx| {
        source.update(cx, |state, cx| {
            state.set_value("alpha\ncopy", window, cx);
            state.set_selected_range(6..10, cx);
        });
        window.click("other-input", cx);
        window.input("other", cx);
        window.right_click(source_id, cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.press("down", cx);
        window.press("down", cx);
        window.press("right", cx);
        window
            .within("submenu")
            .within("popup-menu")
            .hover(1usize, cx);
    })
    .unwrap();
    cx.run_until_parked();
    // Native pointer events run in separate app updates. Let dismissal
    // subscriptions run before another frame can refocus the open menu.
    cx.update_window(handle.into(), |_, window, cx| {
        let position = window
            .within("submenu")
            .within("popup-menu")
            .find(1usize)
            .bounds()
            .center();
        window.dispatch_event(
            MouseDownEvent {
                button: MouseButton::Left,
                position,
                click_count: 1,
                first_mouse: false,
                modifiers: Default::default(),
            }
            .to_platform_input(),
            cx,
        );
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        let position = window
            .within("submenu")
            .within("popup-menu")
            .find(1usize)
            .bounds()
            .center();
        window.dispatch_event(
            MouseUpEvent {
                button: MouseButton::Left,
                position,
                click_count: 1,
                modifiers: Default::default(),
            }
            .to_platform_input(),
            cx,
        );
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("popup-menu").is_none());
        assert_eq!(source.read(cx).selected_range(), 0..10);
        assert_eq!(source.read(cx).value().as_ref(), "alpha\ncopy");
        assert_eq!(other.read(cx).value().as_ref(), "other");
        assert!(source.focus_handle(cx).is_focused(window));
    })
    .unwrap();
}

/// Pointing at another item closes a submenu the keyboard had entered, so the
/// parent menu must take focus back for its keys to keep working.
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
#[creso_kit::test]
fn hovering_away_from_a_keyboard_entered_submenu_refocuses_its_parent(cx: &mut TestAppContext) {
    cx.update(creso_kit::init);
    let (handle, inputs) = common::open_window(cx, Some(size(px(640.), px(480.))), |window, cx| {
        cx.new(|cx| ContextMenuInputs {
            source: cx.new(|cx| TextareaState::new(window, cx)),
            other: cx.new(|cx| InputState::new(window, cx)),
        })
    });
    let source_id = inputs.read_with(cx, |inputs, _| ("input", inputs.source.entity_id()));
    let mut press = Point::default();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        press = window.find(source_id).bounds().center();
        window.right_click(source_id, cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.press("down", cx);
        window.press("down", cx);
        // There is room on the right, so the submenu opens there.
        window.press("right", cx);
        window.render_frame(cx);
        assert_eq!(
            window.within("submenu").find("popup-menu").focused(),
            Some(true)
        );

        // The menu opens at the press, so its first item lies just below it.
        let parent = window
            .find_all("popup-menu")
            .into_iter()
            .map(|menu| menu.bounds())
            .find(|bounds| bounds.contains(&(press + point(px(8.), px(8.)))))
            .unwrap();
        let first_item = window
            .find_all(0usize)
            .into_iter()
            .map(|item| item.bounds())
            .find(|bounds| parent.contains(&bounds.center()))
            .unwrap();
        window.dispatch_event(
            MouseMoveEvent {
                position: first_item.center(),
                pressed_button: None,
                modifiers: Default::default(),
            }
            .to_platform_input(),
            cx,
        );
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("submenu").is_none());
        window.press("escape", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("popup-menu").is_none());
    })
    .unwrap();
}
