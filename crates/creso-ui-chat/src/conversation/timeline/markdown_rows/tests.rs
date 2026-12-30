use creso_agents::{ChatMessage, ChatMessageRole};
use creso_kit::TestAppContext;
use creso_kit::base::text::MAX_SYNC_FULL_REPLACE_BYTES;

use super::{MarkdownPart, RowMessage, TimelineMarkdown, held_parts, holds_state};

fn message(id: u64, role: ChatMessageRole, text: &str) -> ChatMessage {
    ChatMessage {
        id,
        role,
        text: text.to_owned(),
        thinking: String::new(),
        tool_calls: Vec::new(),
        context_chips: Vec::new(),
        checkpoint: None,
        plan: None,
        is_streaming: false,
        created_at_secs: None,
        provider: None,
        answer_start: None,
    }
}

/// Markdown whose full replacement is parsed on the background executor.
fn long_markdown() -> String {
    "A paragraph of a long answer.\n\n".repeat(MAX_SYNC_FULL_REPLACE_BYTES / 20)
}

const NONE: [MarkdownPart; 0] = [];

fn parts_of(parts: &[(MarkdownPart, String)]) -> Vec<MarkdownPart> {
    parts.iter().map(|(part, _)| *part).collect()
}

#[test]
fn only_bodies_parsed_in_the_background_or_streaming_hold_a_state() {
    assert!(!holds_state(MAX_SYNC_FULL_REPLACE_BYTES, false));
    assert!(holds_state(MAX_SYNC_FULL_REPLACE_BYTES + 1, false));
    assert!(holds_state(0, true));

    let short = message(1, ChatMessageRole::Assistant, "Done, **all** tests pass.");
    assert_eq!(parts_of(&held_parts(&short, true, false)), NONE);

    let long = message(2, ChatMessageRole::Assistant, &long_markdown());
    let parts = held_parts(&long, false, false);
    assert_eq!(parts_of(&parts), [MarkdownPart::Body(0)]);
    // A message being edited shows the edit box instead of its body.
    assert_eq!(parts_of(&held_parts(&long, false, true)), NONE);

    let mut streaming = short;
    streaming.is_streaming = true;
    assert_eq!(
        parts_of(&held_parts(&streaming, false, false)),
        [MarkdownPart::Body(0)]
    );
}

#[test]
fn held_bodies_render_the_linkified_text() {
    // Under the limit as typed, over it once every `www.` link is spelled out.
    let text = "see www.example.org/a ".repeat(MAX_SYNC_FULL_REPLACE_BYTES / 30);
    assert!(text.len() <= MAX_SYNC_FULL_REPLACE_BYTES);
    let msg = message(1, ChatMessageRole::Assistant, &text);
    let parts = held_parts(&msg, false, false);
    assert_eq!(parts_of(&parts), [MarkdownPart::Body(0)]);
    assert!(
        parts
            .iter()
            .all(|(_, shown)| shown.contains("](https://www.example.org/a)"))
    );
}

#[test]
fn long_thinking_holds_a_state_only_while_expanded() {
    let mut msg = message(1, ChatMessageRole::Assistant, "Short answer.");
    msg.thinking = long_markdown();
    assert_eq!(parts_of(&held_parts(&msg, false, false)), NONE);
    assert_eq!(
        parts_of(&held_parts(&msg, true, false)),
        [MarkdownPart::Thinking]
    );
}

#[creso_kit::test]
fn a_row_is_ready_once_its_long_body_is_parsed(cx: &TestAppContext) {
    cx.update(creso_kit::init);
    let messages = [
        message(10, ChatMessageRole::User, "Explain it"),
        message(11, ChatMessageRole::Assistant, &long_markdown()),
    ];
    let shown = |row: usize| {
        messages.get(row).map(|msg| RowMessage {
            msg,
            thinking_expanded: false,
            editing: false,
        })
    };
    let mut held = TimelineMarkdown::default();
    let updates = held.updates(0..3, shown);
    assert_eq!(updates.len(), 2, "both messages are looked at once");
    cx.update(|cx| held.apply(updates, cx));
    assert_eq!(held.states(10).len(), 0);
    assert_eq!(held.states(11).len(), 1);
    cx.read(|cx| {
        assert!(held.row_ready(0, cx));
        assert!(!held.row_ready(1, cx), "the long body is still parsing");
        assert!(held.row_ready(2, cx));
    });

    cx.run_until_parked();
    cx.read(|cx| assert!(held.row_ready(1, cx)));
    assert!(
        held.updates(0..3, shown).is_empty(),
        "unchanged rows cost nothing"
    );

    // A rewind removes the long answer, and its state with it.
    held.truncate(1);
    assert_eq!(held.states(11).len(), 0);
    let updates = held.updates(0..3, |row| shown(row).filter(|_| row < 1));
    assert!(updates.is_empty());
}

#[creso_kit::test]
fn a_streaming_row_keeps_its_state_and_stays_ready(cx: &TestAppContext) {
    cx.update(creso_kit::init);
    let mut msg = message(5, ChatMessageRole::Assistant, "Partial");
    msg.is_streaming = true;
    let mut held = TimelineMarkdown::default();
    let update = |held: &TimelineMarkdown, msg: &ChatMessage| {
        held.updates(0..1, |_| {
            Some(RowMessage {
                msg,
                thinking_expanded: false,
                editing: false,
            })
        })
    };
    let updates = update(&held, &msg);
    cx.update(|cx| held.apply(updates, cx));
    let first = held.states(5);
    assert_eq!(first.len(), 1);

    // Growing past the limit while streaming keeps the same state, which stays ready.
    msg.text = format!("Partial{}", long_markdown());
    let updates = update(&held, &msg);
    cx.update(|cx| held.apply(updates, cx));
    let grown = held.states(5);
    assert_eq!(
        grown.first().map(|(_, state)| state.entity_id()),
        first.first().map(|(_, state)| state.entity_id())
    );
    cx.read(|cx| assert!(held.row_ready(0, cx)));

    // Finished and long, the row keeps the state; finished and short, it drops it.
    msg.is_streaming = false;
    let updates = update(&held, &msg);
    cx.update(|cx| held.apply(updates, cx));
    assert_eq!(held.states(5).len(), 1);
    msg.text = String::from("Short after all");
    let updates = update(&held, &msg);
    cx.update(|cx| held.apply(updates, cx));
    assert_eq!(held.states(5).len(), 0);
}

/// Far from the visible rows a message drops its states; back near them it gets new ones, parsed
/// before the row is drawn, for exactly the parts it shows by then.
#[creso_kit::test]
fn a_dropped_row_comes_back_with_the_parts_it_shows(cx: &mut TestAppContext) {
    use MarkdownPart::{Body, Thinking};

    cx.update(creso_kit::init);
    let cx = cx.add_empty_window();
    let mut msg = message(3, ChatMessageRole::Assistant, &long_markdown());
    msg.thinking = long_markdown();
    let mut held = TimelineMarkdown::default();
    // Thinking expanded and message edited, before the row is dropped and after it is back.
    for (name, before, after, parts) in [
        (
            "expanded",
            (true, false),
            (true, false),
            vec![Thinking, Body(0)],
        ),
        (
            "collapsed meanwhile",
            (true, false),
            (false, false),
            vec![Body(0)],
        ),
        (
            "expanded meanwhile",
            (false, false),
            (true, false),
            vec![Thinking, Body(0)],
        ),
        ("edited", (true, true), (true, true), vec![Thinking]),
    ] {
        for (step, (thinking_expanded, editing)) in [before, after].into_iter().enumerate() {
            let updates = held.updates(0..1, |_| {
                Some(RowMessage {
                    msg: &msg,
                    thinking_expanded,
                    editing,
                })
            });
            cx.update(|_, cx| held.apply(updates, cx));
            if step == 0 {
                cx.run_until_parked();
                cx.update(|window, cx| {
                    held.keep_near(0..1, window, cx);
                    held.keep_near(8..9, window, cx);
                });
                assert_eq!(held.held_messages(), 0, "{name}: far away");
            }
        }
        let back: Vec<_> = held.states(3).iter().map(|(part, _)| *part).collect();
        assert_eq!(back, parts, "{name}");
        cx.update(|_, cx| {
            assert!(held.row_ready(0, cx), "{name}: the list has its height");
            held.settle(0, cx);
            for (part, state) in held.states(3) {
                assert!(!state.read(cx).is_parsing(), "{name}: {part:?}");
            }
        });
    }
}
