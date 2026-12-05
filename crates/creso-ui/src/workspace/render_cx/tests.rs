use gpui_kit::{AppContext as _, TestAppContext};

use super::weak_listener;

struct Counter {
    total: usize,
}

#[gpui_kit::test]
fn listener_updates_the_live_entity(cx: &mut TestAppContext) {
    let counter = cx.new(|_| Counter { total: 0 });
    let listener = weak_listener(
        counter.downgrade(),
        |counter: &mut Counter, step: &usize, _, _| {
            counter.total += step;
        },
    );
    let window = cx.add_empty_window();
    window.update(|window, cx| {
        listener(&2, window, cx);
        listener(&3, window, cx);
    });
    assert_eq!(cx.read(|cx| counter.read(cx).total), 5);
}

#[gpui_kit::test]
fn listener_does_nothing_once_the_entity_is_gone(cx: &mut TestAppContext) {
    let counter = cx.new(|_| Counter { total: 0 });
    let calls = std::rc::Rc::new(std::cell::Cell::new(0_usize));
    let seen = calls.clone();
    let listener = weak_listener(
        counter.downgrade(),
        move |_: &mut Counter, (): &(), _, _| {
            seen.set(seen.get() + 1);
        },
    );
    drop(counter);
    cx.run_until_parked();
    let window = cx.add_empty_window();
    window.update(|window, cx| listener(&(), window, cx));
    assert_eq!(calls.get(), 0);
}
