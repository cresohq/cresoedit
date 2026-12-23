use std::collections::HashMap;

use creso_core::LanguageId;

use super::*;

fn tab(extension_id: &str, item_id: &str) -> ExtensionDocument {
    ExtensionDocument {
        extension_id: extension_id.into(),
        item_id: item_id.into(),
        revision: "r1".into(),
        close_after_save: false,
    }
}

fn note(text: &str) -> Document {
    Document::new_scratch(DocumentId::new(7), "Note", LanguageId::Markdown, text)
}

fn saved(text: &str, line_ending: LineEnding) -> SavedDocument {
    SavedDocument {
        sent: SentDocument::new(&tab("joplin", "note"), text.into(), line_ending),
        revision: "r2".into(),
    }
}

#[test]
fn a_clean_tab_takes_the_text_and_the_revision() {
    let (mut tab, mut doc) = (tab("joplin", "note"), note("old\n"));
    let outcome = take_over(&mut tab, &mut doc, false, &saved("new\n", LineEnding::Lf));
    assert_eq!(outcome, TakeOver::NewText);
    assert_eq!(doc.text(), "new\n");
    assert_eq!(tab.revision, "r2");
    assert!(!doc.is_dirty());

    // The next edit counts from the taken text.
    doc.sync_content("old\n");
    assert!(doc.is_dirty());
    doc.sync_content("new\n");
    assert!(!doc.is_dirty());
}

#[test]
fn a_clean_tab_takes_the_line_ending() {
    let (mut tab, mut doc) = (tab("joplin", "note"), note("a\nb\n"));
    let outcome = take_over(
        &mut tab,
        &mut doc,
        false,
        &saved("a\nb\n", LineEnding::Crlf),
    );
    assert_eq!(outcome, TakeOver::NewLineEnding);
    assert_eq!(doc.line_ending(), LineEnding::Crlf);
    assert_eq!(tab.revision, "r2");
    assert!(!doc.is_dirty());

    let outcome = take_over(
        &mut tab,
        &mut doc,
        false,
        &saved("c\nd\n", LineEnding::Crlf),
    );
    assert_eq!(outcome, TakeOver::NewText);
    assert_eq!(doc.text(), "c\nd\n");
    assert_eq!(doc.line_ending(), LineEnding::Crlf);
    assert!(!doc.is_dirty());
}

#[test]
fn the_same_text_only_brings_the_revision() {
    let (mut tab, mut doc) = (tab("joplin", "note"), note("same\n"));
    let outcome = take_over(&mut tab, &mut doc, false, &saved("same\n", LineEnding::Lf));
    assert_eq!(outcome, TakeOver::SameText);
    assert_eq!(tab.revision, "r2");
    assert!(!doc.is_dirty());
}

#[test]
fn a_tab_with_unsaved_edits_keeps_them_and_its_revision() {
    let (mut tab, mut doc) = (tab("joplin", "note"), note("old\n"));
    doc.sync_content("mine\n");
    let outcome = take_over(&mut tab, &mut doc, false, &saved("new\n", LineEnding::Lf));
    assert_eq!(outcome, TakeOver::Preserved);
    assert_eq!(doc.text(), "mine\n");
    assert_eq!(tab.revision, "r1");
    assert!(doc.is_dirty());
}

#[test]
fn a_tab_with_a_running_save_is_left_alone() {
    let (mut tab, mut doc) = (tab("joplin", "note"), note("old\n"));
    let outcome = take_over(&mut tab, &mut doc, true, &saved("new\n", LineEnding::Lf));
    assert_eq!(outcome, TakeOver::Preserved);
    assert_eq!(doc.text(), "old\n");
    assert_eq!(tab.revision, "r1");
}

#[test]
fn only_the_same_item_of_the_same_extension_matches() {
    let sent = saved("new\n", LineEnding::Lf).sent;
    let mut tabs = HashMap::from([
        (DocumentId::new(1), tab("joplin", "other")),
        (DocumentId::new(2), tab("notes", "note")),
    ]);
    assert_eq!(tab_showing(&sent, &tabs), None);
    tabs.insert(DocumentId::new(3), tab("joplin", "note"));
    assert_eq!(tab_showing(&sent, &tabs), Some(DocumentId::new(3)));
}
