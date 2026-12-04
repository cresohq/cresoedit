
use std::path::PathBuf;

use creso_git::{BlameCommit, LineBlame, parse_blame_porcelain};
use gpui_kit::{Bounds, point, px, size};

use super::{
    EditorBlameCache, blame_label_bounds, format_inline_blame, format_relative_time,
    truncate_summary,
};

#[test]
fn formats_relative_times_across_all_ranges() {
    let now = 1_700_000_000;
    assert_eq!(format_relative_time(now + 10, now), "just now");
    assert_eq!(format_relative_time(now, now), "just now");
    assert_eq!(format_relative_time(now - 59, now), "just now");
    assert_eq!(format_relative_time(now - 60, now), "1 minute ago");
    assert_eq!(format_relative_time(now - 180, now), "3 minutes ago");
    assert_eq!(format_relative_time(now - 3_600, now), "1 hour ago");
    assert_eq!(format_relative_time(now - 5 * 3_600, now), "5 hours ago");
    assert_eq!(format_relative_time(now - 86_400, now), "1 day ago");
    assert_eq!(format_relative_time(now - 4 * 86_400, now), "4 days ago");
    assert_eq!(format_relative_time(now - 30 * 86_400, now), "1 month ago");
    assert_eq!(format_relative_time(now - 90 * 86_400, now), "3 months ago");
    assert_eq!(format_relative_time(now - 365 * 86_400, now), "1 year ago");
    assert_eq!(format_relative_time(now - 800 * 86_400, now), "2 years ago");
}

#[test]
fn truncates_long_commit_summaries_cleanly() {
    assert_eq!(truncate_summary("  short msg  ", 20), "short msg");
    assert_eq!(truncate_summary("hello world", 8), "hello w…");
    assert_eq!(truncate_summary("hello   world", 8), "hello…");
}

#[test]
fn formats_committed_and_uncommitted_inline_blame() {
    let now = 1_700_000_000;
    assert_eq!(
        format_inline_blame(LineBlame::Uncommitted, now),
        "You, Uncommitted changes"
    );

    let commit = BlameCommit {
        hash: "a".repeat(40),
        short_hash: String::from("aaaaaaa"),
        author: String::from("Ada Lovelace"),
        timestamp: now - 3 * 86_400,
        summary: String::from("Add inline Git blame"),
    };
    assert_eq!(
        format_inline_blame(LineBlame::Committed(&commit), now),
        "Ada Lovelace, 3 days ago • Add inline Git blame"
    );

    let minimal = BlameCommit {
        hash: "b".repeat(40),
        short_hash: String::from("bbbbbbb"),
        author: String::new(),
        timestamp: 0,
        summary: String::new(),
    };
    assert_eq!(
        format_inline_blame(LineBlame::Committed(&minimal), now),
        "Unknown"
    );
}

#[test]
fn blame_cache_remaps_live_edits_and_checks_identity() {
    let raw = "\
aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa 1 1 1
author Alice
author-time 1700000000
summary Line one
filename src/lib.rs
\tone
bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb 2 2 1
author Bob
author-time 1700000000
summary Line two
filename src/lib.rs
\ttwo
";
    let head_blame = parse_blame_porcelain(raw.as_bytes());
    let mut cache = EditorBlameCache::new(
        PathBuf::from("/repo/src/lib.rs"),
        String::from("one\ntwo\n"),
        head_blame,
        "one\ntwo\n",
    );
    assert!(cache.matches_doc_path(PathBuf::from("/repo/src/lib.rs").as_path()));
    assert!(!cache.matches_doc_path(PathBuf::from("/repo/src/other.rs").as_path()));
    assert!(matches!(cache.line(0), Some(LineBlame::Committed(_))));

    cache.remap("inserted\none\ntwo\n");
    assert_eq!(cache.line(0), Some(LineBlame::Uncommitted));
    assert!(matches!(cache.line(1), Some(LineBlame::Committed(_))));
}

#[test]
fn blame_label_bounds_clips_outside_viewport_or_narrow_tail() {
    let viewport = Bounds::new(point(px(40.0), px(20.0)), size(px(400.0), px(200.0)));

    // Normal line inside viewport.
    let anchor = Bounds::new(point(px(120.0), px(60.0)), size(px(0.0), px(18.0)));
    let placed = blame_label_bounds(viewport, anchor, 1.0);
    assert!(placed.is_some());

    // Line scrolled above viewport -> hidden.
    let above = Bounds::new(point(px(120.0), px(10.0)), size(px(0.0), px(18.0)));
    assert!(blame_label_bounds(viewport, above, 1.0).is_none());

    // Line reaching right edge of viewport -> hidden so nothing overlaps scrollbar.
    let near_edge = Bounds::new(point(px(410.0), px(60.0)), size(px(0.0), px(18.0)));
    assert!(blame_label_bounds(viewport, near_edge, 1.0).is_none());

    // Anchor scrolled off to the left -> hidden so nothing draws over the gutter.
    let left_of_view = Bounds::new(point(px(20.0), px(60.0)), size(px(0.0), px(18.0)));
    assert!(blame_label_bounds(viewport, left_of_view, 1.0).is_none());
}
