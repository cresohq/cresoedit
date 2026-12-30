use creso_agents::ToolCallStatus;

use super::{Entry, TranscriptView};
use crate::tui::app::TranscriptItem;

fn text(view: &TranscriptView, range: std::ops::Range<usize>) -> Vec<String> {
    view.lines(range).iter().map(ToString::to_string).collect()
}

fn items() -> Vec<TranscriptItem> {
    vec![
        TranscriptItem::User(String::from("hi\nyou")),
        TranscriptItem::Thinking(String::from("hm")),
        TranscriptItem::Tool {
            call_id: String::from("t"),
            label: String::from("Reading"),
            status: ToolCallStatus::Pending,
        },
        TranscriptItem::Assistant(String::from("**Hello**\n\n- a")),
        TranscriptItem::Notice(String::from("one\ntwo")),
    ]
}

#[test]
fn every_entry_is_indented_below_its_mark() {
    let mut view = TranscriptView::default();
    let height = view.update(&items(), 40, true, 0);
    let all = text(&view, 0..height);
    assert_eq!(
        all,
        [
            "",
            &format!("{}hi", crate::tui::glyphs::mark()),
            "  you",
            "",
            "  · thinking",
            "    hm",
            "○ Reading",
            "",
            "● Hello",
            "  ",
            "  • a",
            "  · one",
            "    two",
        ]
    );
    for start in 0..height {
        for end in start..=height {
            assert_eq!(
                Some(text(&view, start..end).as_slice()),
                all.get(start..end),
                "{start}..{end}"
            );
        }
    }
    let hidden = view.update(&items(), 40, false, 0);
    assert_eq!(hidden, height - 3);
    assert!(!text(&view, 0..hidden).contains(&String::from("    hm")));
}

#[test]
fn an_entry_that_did_not_change_is_kept() {
    let mut items = items();
    let mut view = TranscriptView::default();
    view.update(&items, 40, true, 0);
    // What the view holds shows whether an entry was made again.
    if let Some(Entry::Fixed(_, lines)) = view.entries.first_mut() {
        lines.clear();
        lines.push("kept".into());
    }
    if let Some(TranscriptItem::Tool { status, .. }) = items.get_mut(2) {
        *status = ToolCallStatus::Completed;
    }
    if let Some(TranscriptItem::Assistant(text)) = items.get_mut(3) {
        text.push_str(" more");
    }
    let height = view.update(&items, 40, true, 1);
    let shown = text(&view, 0..height);
    for line in ["kept", "● Reading", "  • a more"] {
        assert!(shown.contains(&String::from(line)), "{line}: {shown:?}");
    }
    // Another width formats everything again.
    let height = view.update(&items, 30, true, 1);
    assert!(!text(&view, 0..height).contains(&String::from("kept")));
}

#[test]
fn cleared_entries_do_not_come_back() {
    let mut view = TranscriptView::default();
    view.update(&[TranscriptItem::Notice(String::from("aaa"))], 40, true, 0);
    view.clear();
    let height = view.update(&[TranscriptItem::Notice(String::from("bbb"))], 40, true, 0);
    assert_eq!(text(&view, 0..height), ["  · bbb"]);
}
