use super::*;

/// Applies `replacement` to `text` and returns the edit as the editor reports it.
fn edit(text: &mut String, range: Range<usize>, inserted: &str) -> TextDelta {
    text.replace_range(range.clone(), inserted);
    TextDelta {
        new_end: range.start + inserted.len(),
        range,
        after: Rope::from(text.as_str()),
    }
}

/// Replays `changes` on `mirror` like a full-text tool would.
fn replay(mirror: &mut String, params: &ChangedParams) {
    if let Some(text) = &params.text {
        text.clone_into(mirror);
        return;
    }
    for change in &params.changes {
        mirror.replace_range(
            change.range.clone(),
            change.text.as_deref().unwrap_or_default(),
        );
    }
}

#[test]
fn full_text_tools_can_replay_the_edits() -> Result<(), &'static str> {
    let mut text = String::from("hello world");
    let mut mirror = text.clone();
    let mut pending = PendingChanges::default();
    pending.push(edit(&mut text, 5..5, ","));
    pending.push(edit(&mut text, 7..12, "€uro"));
    pending.push(edit(&mut text, 0..1, ""));
    let update = pending.take(4, Rope::from(text.as_str()), None);
    assert!(pending.is_empty());
    let params = update.params(TextScope::Full)?;
    assert_eq!(params.changes.len(), 3);
    assert_eq!(params.length, text.len());
    assert!(params.visible.is_none());
    replay(&mut mirror, &params);
    assert_eq!(mirror, text);
    Ok(())
}

#[test]
fn visible_tools_get_ranges_and_the_visible_lines() -> Result<(), &'static str> {
    let mut text = String::from("one\ntwo\nthree\n");
    let mut pending = PendingChanges::default();
    pending.push(edit(&mut text, 4..7, "TWO!"));
    let params = pending
        .take(2, Rope::from(text.as_str()), Some(4..9))
        .params(TextScope::Visible)?;
    assert_eq!(
        params.changes,
        [Change {
            range: 4..7,
            new_len: 4,
            text: None
        }]
    );
    assert_eq!(
        params.visible,
        Some(Excerpt {
            range: 4..9,
            text: "TWO!\n".into()
        })
    );
    // Scrolling alone sends only the new visible lines.
    pending.moved();
    assert!(!pending.is_empty());
    let params = pending
        .take(2, Rope::from(text.as_str()), Some(0..4))
        .params(TextScope::Visible)?;
    assert_eq!(params.changes.len(), 0);
    assert_eq!(params.visible.map(|part| part.text), Some("one\n".into()));
    Ok(())
}

#[test]
fn too_many_edits_become_one_replacement() -> Result<(), &'static str> {
    let mut text = String::from("start");
    let mut pending = PendingChanges::default();
    for _ in 0..=MAX_EDITS {
        let end = text.len();
        pending.push(edit(&mut text, end..end, "x"));
    }
    let update = pending.take(9, Rope::from(text.as_str()), None);
    let full = update.params(TextScope::Full)?;
    assert_eq!(full.changes.len(), 0);
    assert_eq!(full.text.as_deref(), Some(text.as_str()));
    let visible = update.params(TextScope::Visible)?;
    assert_eq!(
        visible.changes,
        [Change {
            range: 0..5,
            new_len: text.len(),
            text: None
        }]
    );
    Ok(())
}

#[test]
fn excerpts_stay_on_character_boundaries() {
    let text = Rope::from("a€b");
    assert_eq!(excerpt(&text, Some(2..3)).range, 1..1);
    assert_eq!(excerpt(&text, Some(0..2)).text, "a");
    assert_eq!(excerpt(&text, Some(1..40)).text, "€b");
    assert_eq!(excerpt(&text, None).text, "a€b");
}
