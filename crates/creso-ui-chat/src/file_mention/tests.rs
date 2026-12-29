use std::ops::Range;
use std::path::{Path, PathBuf};

use creso_agents::ContextAttachment;
use creso_kit::component::input::Rope;

use super::MentionQuery;

fn query(draft: &str, selection: Range<usize>, tokens: &[Range<usize>]) -> Option<MentionQuery> {
    let rope = Rope::from_str(draft);
    MentionQuery::locate(&rope, selection, tokens.iter().cloned())
        .map(|range| MentionQuery::new(&rope, range))
}

fn at_end(draft: &str) -> Option<MentionQuery> {
    query(draft, draft.len()..draft.len(), &[])
}

#[test]
fn opens_for_an_at_that_starts_a_word() -> Result<(), &'static str> {
    let empty = at_end("@").ok_or("bare @")?;
    assert_eq!(empty.range, 0..1);
    assert_eq!(empty.text, "");

    let draft = "Prüfe\n  @src/ma";
    let found = at_end(draft).ok_or("after newline")?;
    assert_eq!(draft.get(found.range.clone()), Some("@src/ma"));
    assert_eq!(found.text, "src/ma");

    assert_eq!(
        at_end("Look at @Cargo.toml").map(|query| query.text),
        Some(String::from("Cargo.toml"))
    );
    Ok(())
}

#[test]
fn ignores_e_mail_addresses_and_an_at_inside_a_word() {
    for draft in [
        "mail me@example.com",
        "foo@",
        "a@b",
        "@one@two",
        "no at here",
        "@done ",
        "",
    ] {
        assert_eq!(at_end(draft), None, "{draft:?}");
    }
}

#[test]
fn needs_a_collapsed_caret_at_the_end_of_the_word() -> Result<(), &'static str> {
    let draft = "see @main.rs please";
    let end = "see @main.rs".len();
    let found = query(draft, end..end, &[]).ok_or("caret before space")?;
    assert_eq!(found.text, "main.rs");
    assert_eq!(query(draft, 6..6, &[]), None);
    assert_eq!(query(draft, 4..end, &[]), None);
    assert_eq!(query(draft, 999..999, &[]), None);
    // Inside a multi-byte character.
    assert_eq!(query("@ä", 2..2, &[]), None);
    Ok(())
}

#[test]
fn skips_the_text_of_inserted_attachment_tokens() {
    let draft = "Fix @menu.rs";
    let token: Range<usize> = 4..draft.len();
    assert_eq!(
        query(
            draft,
            draft.len()..draft.len(),
            std::slice::from_ref(&token)
        ),
        None
    );
    let typed_after = format!("{draft}x");
    let end = typed_after.len();
    assert_eq!(
        query(&typed_after, end..end, std::slice::from_ref(&token)),
        None
    );
    let next = format!("{draft} @");
    assert!(query(&next, next.len()..next.len(), &[token]).is_some());
}

#[test]
fn matches_compares_the_located_word_without_rebuilding_it() -> Result<(), &'static str> {
    let rope = Rope::from_str("see @mai");
    let range = MentionQuery::locate(&rope, 8..8, []).ok_or("missing query")?;
    let found = MentionQuery::new(&rope, range);
    assert!(found.matches(&rope, &(4..8)));
    let edited = Rope::from_str("see @max");
    assert!(!found.matches(&edited, &(4..8)));
    assert!(!found.matches(&rope, &(4..7)));
    Ok(())
}

#[test]
fn long_words_stay_plain_text() {
    let draft = format!("@{}", "a".repeat(300));
    assert_eq!(at_end(&draft), None);
}

#[test]
fn picked_paths_become_drag_and_drop_chips() {
    let chip = ContextAttachment::for_path(Path::new("/repo/src/main.rs"));
    assert_eq!(chip.label, "main.rs");
    assert_eq!(chip.path, PathBuf::from("/repo/src/main.rs"));
    assert!(chip.line_range.is_none() && chip.snippet.is_none() && !chip.prompt_skill);
    assert_eq!(
        ContextAttachment::for_path(Path::new("/repo/src")).label,
        "src"
    );
}
