use creso_core::Rope;
use creso_extension_api::language::CompletionItem;
use futures_util::FutureExt as _;
use lsp_types::CompletionItem as MenuItem;

use super::{collect_until, insertion, menu_item, merge, word_range};

fn labels(items: &[MenuItem]) -> Vec<&str> {
    items.iter().map(|item| item.label.as_str()).collect()
}

#[test]
fn extension_items_follow_the_built_in_items_without_duplicates() {
    let builtin = vec![MenuItem {
        label: "format".into(),
        ..MenuItem::default()
    }];
    let extension = vec![
        menu_item(CompletionItem::new("format"), "Fmt", 3, 0),
        menu_item(CompletionItem::new("formatter"), "Fmt", 3, 0),
    ];
    let merged = merge(builtin, extension);
    assert_eq!(labels(&merged), ["format", "formatter"]);
    let detail = merged.get(1).and_then(|item| item.detail.as_deref());
    assert_eq!(detail, Some("Fmt"));
}

#[test]
fn answers_after_the_deadline_are_dropped() {
    let (fast, fast_rx) = async_channel::bounded(1);
    let (_slow, slow_rx) = async_channel::bounded::<Vec<u8>>(1);
    let (dropped, dropped_rx) = async_channel::bounded::<Vec<u8>>(1);
    drop(dropped);
    let _ = fast.try_send(vec![1]);
    // The slow tool never answers; the deadline has passed.
    let answers = collect_until(vec![fast_rx, slow_rx, dropped_rx], async {})
        .now_or_never()
        .unwrap_or_default();
    assert_eq!(answers, [Some(vec![1]), None, None]);
    // Without a deadline, all answered (or closed) replies end the wait.
    let (late, late_rx) = async_channel::bounded(1);
    let _ = late.try_send(vec![2]);
    let answers = collect_until(vec![late_rx], std::future::pending())
        .now_or_never()
        .unwrap_or_default();
    assert_eq!(answers, [Some(vec![2])]);
}

#[test]
fn items_replace_the_word_or_their_range_and_place_the_cursor() {
    // "let x = fo|" with the cursor at 10, the word starting at 8.
    let mut item = CompletionItem::new("foo");
    item.insert = Some("foo()".into());
    item.cursor = Some(4);
    let menu = menu_item(item, "Ext", 10, 8);
    let placed = insertion(&menu, &(8..10));
    assert_eq!(placed.as_ref().and_then(|p| p.range.clone()), Some(8..10));
    assert_eq!(
        placed.as_ref().map(|p| p.selections.clone()),
        Some(std::iter::once(12..12).collect::<Vec<_>>())
    );
    // The user typed one more character before accepting: it is replaced too.
    let placed = insertion(&menu, &(8..11));
    assert_eq!(placed.and_then(|p| p.range), Some(8..11));

    let mut item = CompletionItem::new("a.b");
    item.replace = Some(6..10);
    let placed = insertion(&menu_item(item, "Ext", 10, 8), &(8..10));
    assert_eq!(placed.as_ref().and_then(|p| p.range.clone()), Some(6..10));
    assert_eq!(
        placed.map(|p| p.selections),
        Some(std::iter::once(9..9).collect::<Vec<_>>())
    );

    // Items from elsewhere keep the default insertion.
    assert!(insertion(&MenuItem::default(), &(0..1)).is_none());
}

#[test]
fn built_in_items_do_not_replace_the_trigger_character() {
    let text = Rope::from("self.fo");
    assert_eq!(word_range(&text, &(4..7)), 5..7);
    assert_eq!(word_range(&text, &(5..7)), 5..7);
    assert_eq!(word_range(&text, &(7..7)), 7..7);
}
