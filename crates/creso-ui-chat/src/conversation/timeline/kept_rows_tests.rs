//! Reading through a long chat holds only the Markdown of the rows near the visible ones, and a row
//! that comes back looks as it did before.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::rc::Rc;

use creso_kit::base::text::MAX_SYNC_FULL_REPLACE_BYTES;
use creso_kit::component::text::TextViewState;
use creso_kit::{
    ListOffset, Pixels, ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext, WeakEntity,
    WindowHandle, point, px,
};

use super::markdown_rows::RowMessage;
use super::scroll_tests::{Host, Row, VIEWPORT, assistant, item_height, open, scroll_top};

/// Long answers of a chat, each after a short question.
const ANSWERS: usize = 24;
/// Pixels of one wheel step: less than the list measures ahead, so no step is cut short by a row
/// whose height is not known yet.
const STEP: f32 = 150.0;
/// The most messages held at once: an answer is taller than the kept space, which so touches at
/// most two rows of a pair, and the prepared rows above and below hold an answer in every other.
const MOST_HELD: usize = 6;

/// An answer of several blocks, too long to be parsed in the frame that draws it.
fn answer(index: usize) -> String {
    let mut text = format!("## Answer {index}\n\nIt has `code`, **bold** text and a table.\n\n");
    for part in 0..18 + index % 5 {
        let _ = write!(
            text,
            "A paragraph of part {part}, long enough to wrap over a few lines of the list, as the \
             text of an answer does.\n\n```rust\nfn part_{index}_{part}(value: usize) -> usize {{\n    \
             value + {part}\n}}\n```\n\n| File | Lines |\n|---|---:|\n| `a_{part}.rs` | {index} |\n\n\
             - one\n- two\n\n"
        );
    }
    assert!(text.len() > MAX_SYNC_FULL_REPLACE_BYTES);
    text
}

fn answer_id(index: usize) -> u64 {
    index as u64 + 1
}

/// The row of the answer `index`.
const fn answer_row(index: usize) -> usize {
    2 * index + 1
}

fn chat() -> Vec<Row> {
    (0..ANSWERS)
        .flat_map(|index| {
            let answer = assistant(answer_id(index), answer(index));
            [Row::Fixed(60.0), Row::Message(Box::new(answer))]
        })
        .collect()
}

fn wheel(pixels: f32, cx: &mut VisualTestContext) {
    cx.simulate_event(ScrollEvent {
        position: point(px(200.0), px(VIEWPORT / 2.0)),
        delta: ScrollDelta::Pixels(point(px(0.0), px(pixels))),
        ..ScrollEvent::default()
    });
    cx.run_until_parked();
}

/// Draws a frame without running background tasks, as when a row is shown at once.
fn draw_at_once(cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
}

fn held_messages(window: WindowHandle<Host>, cx: &VisualTestContext) -> usize {
    window
        .read_with(cx, |host, _| {
            host.timeline.1.markdown.borrow().held_messages()
        })
        .unwrap_or_default()
}

fn state(
    window: WindowHandle<Host>,
    index: usize,
    cx: &VisualTestContext,
) -> Option<WeakEntity<TextViewState>> {
    window
        .read_with(cx, |host, _| {
            let states = host.timeline.markdown_states(answer_id(index));
            states.first().map(|(_, state)| state.downgrade())
        })
        .ok()
        .flatten()
}

fn rendered_text(window: WindowHandle<Host>, index: usize, cx: &VisualTestContext) -> String {
    state(window, index, cx)
        .and_then(|state| {
            state
                .read_with(cx, |state, _| state.rendered_text().as_str().to_owned())
                .ok()
        })
        .unwrap_or_default()
}

fn reveal(window: WindowHandle<Host>, row: usize, cx: &mut VisualTestContext) {
    let revealed = window.update(cx, |host, _, cx| {
        host.timeline.reveal_message(row, host.rows.len());
        cx.notify();
    });
    assert!(revealed.is_ok(), "the window is open");
}

/// Scrolls from the newest answer to the start of the chat. Returns the height of every answer
/// and the place after each step.
fn read_to_the_start(
    window: WindowHandle<Host>,
    cx: &mut VisualTestContext,
) -> (BTreeMap<usize, Pixels>, Vec<ListOffset>) {
    let start = ListOffset {
        item_ix: 0,
        offset_in_item: px(0.0),
    };
    let mut heights = BTreeMap::new();
    let mut places = vec![scroll_top(window, cx)];
    while places.last() != Some(&start) {
        wheel(STEP, cx);
        let place = scroll_top(window, cx);
        assert_ne!(places.last(), Some(&place), "the wheel scrolls the chat");
        for index in (place.item_ix / 2)..ANSWERS.min(place.item_ix / 2 + 1) {
            heights.insert(index, item_height(window, answer_row(index), cx));
        }
        let held = held_messages(window, cx);
        assert!(
            (1..=MOST_HELD).contains(&held),
            "{held} messages are held at {place:?}"
        );
        places.push(place);
    }
    (heights, places)
}

#[creso_kit::test]
fn reading_on_holds_no_more_messages_and_reading_back_shows_the_same(cx: &mut TestAppContext) {
    let (window, mut cx) = open(chat(), cx);
    cx.run_until_parked();
    let (heights, places) = read_to_the_start(window, &mut cx);
    assert_eq!(heights.len(), ANSWERS, "every answer was drawn");
    assert!(state(window, ANSWERS - 1, &cx).is_none(), "it was dropped");

    // The last step ended at the start of the chat, so it was shorter than the others.
    let mut back = places.iter().rev().skip(1);
    show_place(window, back.next().copied().unwrap_or_default(), &mut cx);
    for expected in back {
        wheel(-STEP, &mut cx);
        let place = scroll_top(window, &cx);
        assert_eq!(place.item_ix, expected.item_ix);
        assert!(
            (place.offset_in_item - expected.offset_in_item).abs() < px(0.5),
            "{place:?} instead of {expected:?}"
        );
        assert!(held_messages(window, &cx) <= MOST_HELD);
    }
}

fn show_place(window: WindowHandle<Host>, place: ListOffset, cx: &mut VisualTestContext) {
    let moved = window.update(cx, |host, _, cx| {
        host.timeline.0.scroll_to(place);
        cx.notify();
    });
    assert!(moved.is_ok(), "the window is open");
    cx.run_until_parked();
}

#[creso_kit::test]
fn a_dropped_row_is_whole_in_its_first_frame(cx: &mut TestAppContext) {
    let (window, mut cx) = open(chat(), cx);
    cx.run_until_parked();
    let (heights, _) = read_to_the_start(window, &mut cx);

    for index in [ANSWERS - 1, 12, 18, 5] {
        assert!(state(window, index, &cx).is_none(), "{index} was dropped");
        reveal(window, answer_row(index), &mut cx);
        draw_at_once(&mut cx);
        assert_eq!(
            Some(&item_height(window, answer_row(index), &cx)),
            heights.get(&index),
            "the height of answer {index}"
        );
        let text = rendered_text(window, index, &cx);
        assert!(
            text.contains(&format!("fn part_{index}_11(")),
            "answer {index} shows {text:?}"
        );
        cx.run_until_parked();
        assert_eq!(
            scroll_top(window, &cx),
            ListOffset {
                item_ix: answer_row(index),
                offset_in_item: px(0.0)
            },
            "answer {index} stays where it was shown"
        );
    }
}

#[creso_kit::test]
fn a_dropped_row_gets_its_block_heights_back_and_its_neighbors_are_prepared(
    cx: &mut TestAppContext,
) {
    const SHOWN: usize = 12;
    let (window, mut cx) = open(chat(), cx);
    cx.run_until_parked();
    read_to_the_start(window, &mut cx);
    assert!(state(window, SHOWN, &cx).is_none(), "it was dropped");

    // What the list does before it draws the row.
    let row = answer_row(SHOWN);
    let readied = window.update(&mut cx, |host, _, cx| {
        let rows = &host.timeline.1;
        let updates = rows.prepare_row(row, |row| match host.rows.get(row) {
            Some(Row::Message(msg)) => Some(RowMessage {
                msg,
                thinking_expanded: false,
                editing: false,
            }),
            _ => None,
        });
        rows.apply(row, updates, cx);
    });
    assert!(readied.is_ok(), "the window is open");
    let blocks = state(window, SHOWN, &cx).and_then(|state| {
        state
            .read_with(&cx, |state, _| state.measured_blocks())
            .ok()
    });
    let heights = format!("{blocks:?}").matches("px").count();
    assert!(heights > 50, "{heights} heights: {blocks:?}");

    // The answers before and after it are not drawn, but parsed before they scroll in.
    cx.run_until_parked();
    for neighbor in [SHOWN - 1, SHOWN + 1] {
        let text = rendered_text(window, neighbor, &cx);
        assert!(text.contains(&format!("fn part_{neighbor}_11(")), "{text}");
    }
}

#[creso_kit::test]
fn a_row_with_a_selection_keeps_its_text(cx: &mut TestAppContext) {
    let (window, mut cx) = open(chat(), cx);
    cx.run_until_parked();
    let selected = ANSWERS - 1;
    let before = state(window, selected, &cx);
    let text = before.as_ref().and_then(|state| {
        let selected = state.update(&mut cx, |state, cx| {
            state.select_all(cx);
            state.selected_text()
        });
        selected.ok()
    });
    assert!(text.as_ref().is_some_and(|text| text.contains("Answer 23")));

    reveal(window, 0, &mut cx);
    cx.run_until_parked();
    let after = state(window, selected, &cx);
    assert_eq!(after, before, "it keeps its state");
    let still_selected =
        after.and_then(|state| state.read_with(&cx, |state, _| state.selected_text()).ok());
    assert_eq!(still_selected, text);
}

#[creso_kit::test]
fn an_answer_written_while_out_of_view_comes_back_whole(cx: &mut TestAppContext) {
    let mut rows = chat();
    let mut written = assistant(answer_id(ANSWERS), answer(ANSWERS));
    written.is_streaming = true;
    rows.push(Row::Message(Box::new(written.clone())));
    let row = rows.len() - 1;
    let (window, mut cx) = open(rows, cx);
    cx.run_until_parked();
    let short = item_height(window, row, &cx);

    reveal(window, 0, &mut cx);
    cx.run_until_parked();
    assert!(state(window, ANSWERS, &cx).is_none(), "it was dropped");

    // It grows, and later ends, while the start of the chat is shown.
    for (more, streaming) in [("one", true), ("two", false)] {
        let _ = write!(written.text, "\n\nThe end, part {more}.");
        written.is_streaming = streaming;
        let updated = window.update(&mut cx, |host, _, cx| {
            let mut rows = chat();
            rows.push(Row::Message(Box::new(written.clone())));
            host.rows = Rc::new(rows);
            cx.notify();
        });
        assert!(updated.is_ok(), "the window is open");
        cx.run_until_parked();
        reveal(window, row, &mut cx);
        draw_at_once(&mut cx);
        let text = rendered_text(window, ANSWERS, &cx);
        assert!(
            text.trim_end().ends_with(&format!("part {more}.")),
            "{text}"
        );
        assert!(item_height(window, row, &cx) > short);
        reveal(window, 0, &mut cx);
        cx.run_until_parked();
    }
}

#[creso_kit::test]
fn a_closed_timeline_frees_every_message(cx: &mut TestAppContext) {
    let (window, mut cx) = open(chat(), cx);
    cx.run_until_parked();
    wheel(STEP, &mut cx);
    let held = state(window, ANSWERS - 1, &cx);
    assert!(held.is_some(), "the newest answer is held");
    let closed = window.update(&mut cx, |host, _, cx| {
        host.timeline = super::Timeline::new();
        host.rows = Rc::new(Vec::new());
        cx.notify();
    });
    assert!(closed.is_ok(), "the window is open");
    cx.run_until_parked();
    // The window keeps the frame it drew last until the next one replaced it.
    draw_at_once(&mut cx);
    cx.run_until_parked();
    let left = held.and_then(|held| held.upgrade());
    assert!(left.is_none(), "the message is still in memory");
}
