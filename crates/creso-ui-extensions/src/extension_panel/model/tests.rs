use creso_extensions::ui::panel::{Row, Tone};

use super::{MAX_PAGES, PAGE, PageCache, move_cursor};

fn rows(first: usize, count: usize) -> Vec<Row> {
    (first..first + count)
        .map(|index| Row {
            id: index.to_string(),
            title: format!("Row {index}"),
            subtitle: None,
            icon: None,
            tone: Tone::Default,
        })
        .collect()
}

fn title(cache: &PageCache, index: usize) -> Option<String> {
    cache.row(index).map(|row| row.title.clone())
}

#[test]
fn only_visible_pages_and_their_neighbours_are_requested_once() {
    let mut cache = PageCache::default();
    cache.set_total(10_000);
    assert_eq!(cache.missing(0..20), vec![0, 1]);
    assert!(cache.loading());
    assert_eq!(cache.missing(0..20), Vec::<usize>::new());
    assert_eq!(cache.missing(PAGE * 40..PAGE * 40 + 20), vec![39, 40, 41]);
    cache.set_total(0);
    assert_eq!(cache.missing(0..20), Vec::<usize>::new());
}

#[test]
fn the_last_page_is_the_limit() {
    let mut cache = PageCache::default();
    cache.set_total(PAGE + 3);
    assert_eq!(cache.missing(PAGE..PAGE + 3), vec![0, 1]);
}

#[test]
fn answers_fill_pages_and_stale_answers_are_dropped() {
    let mut cache = PageCache::default();
    cache.set_total(500);
    let revision = cache.revision();
    cache.missing(0..10);
    assert!(cache.insert(0, revision, rows(0, PAGE), 500));
    assert_eq!(title(&cache, 3).as_deref(), Some("Row 3"));
    cache.invalidate();
    assert!(!cache.insert(1, revision, rows(PAGE, PAGE), 500));
    // Old rows stay visible until the new ones arrive.
    assert_eq!(title(&cache, 3).as_deref(), Some("Row 3"));
    assert_eq!(cache.missing(0..10), vec![0, 1]);
    let revision = cache.revision();
    assert!(cache.insert(0, revision, rows(100, PAGE), 400));
    assert_eq!(title(&cache, 3).as_deref(), Some("Row 103"));
    assert_eq!(cache.total(), 400);
    // Page 1 was asked for with the new revision and is still on its way.
    assert_eq!(cache.missing(0..10), Vec::<usize>::new());
}

#[test]
fn a_new_query_drops_the_rows_of_the_old_one() {
    let mut cache = PageCache::default();
    cache.set_total(500);
    let revision = cache.revision();
    cache.missing(0..10);
    cache.insert(0, revision, rows(0, PAGE), 500);
    cache.reset(7);
    assert!(cache.row(0).is_none());
    assert_eq!(cache.total(), 7);
    assert_eq!(cache.missing(0..7), vec![0]);
}

#[test]
fn failed_pages_are_requested_again() {
    let mut cache = PageCache::default();
    cache.set_total(40);
    let revision = cache.revision();
    assert_eq!(cache.missing(0..10), vec![0]);
    cache.failed(0, revision);
    assert!(!cache.loading());
    assert_eq!(cache.missing(0..10), vec![0]);
    // A failure of an older revision changes nothing.
    cache.invalidate();
    cache.missing(0..10);
    cache.failed(0, revision);
    assert!(cache.loading());
}

#[test]
fn far_pages_are_evicted_first() {
    let mut cache = PageCache::default();
    cache.set_total(PAGE * 1000);
    for page in 0..=MAX_PAGES + 6 {
        let revision = cache.revision();
        cache.missing(page * PAGE..page * PAGE + 1);
        cache.insert(page, revision, rows(page * PAGE, PAGE), PAGE * 1000);
    }
    assert!(cache.row(0).is_none());
    assert!(cache.row((MAX_PAGES + 6) * PAGE).is_some());
    assert!(cache.pages.len() <= MAX_PAGES + 1);
}

#[test]
fn the_cursor_stays_inside_the_list() {
    assert_eq!(move_cursor(None, 1, 5), Some(0));
    assert_eq!(move_cursor(Some(0), -1, 5), Some(0));
    assert_eq!(move_cursor(Some(3), 5, 5), Some(4));
    assert_eq!(move_cursor(Some(2), 1, 5), Some(3));
    assert_eq!(move_cursor(Some(2), 1, 0), None);
}
