use super::super::layout::TileKey;
use super::{MAX_IN_FLIGHT, Ticket, TileCache};

const fn key(column: u32, scale_milli: u32) -> TileKey {
    TileKey {
        page: 0,
        scale_milli,
        column,
        row: 0,
    }
}

fn cache(budget: usize) -> TileCache<u32> {
    let mut cache = TileCache::with_budget(budget);
    cache.set_scale(1000);
    cache
}

/// Requests `key` and answers it with `image` of `bytes`.
fn load(cache: &mut TileCache<u32>, key: TileKey, image: u32, bytes: usize) -> Vec<u32> {
    let tickets = cache.take_requests(&[key]);
    let Some(ticket) = tickets.first().copied() else {
        return Vec::new();
    };
    let (taken, dropped) = cache.insert(ticket, image, bytes);
    assert!(taken);
    dropped
}

#[test]
fn requests_skip_cached_waiting_and_foreign_tiles_and_respect_the_slots() {
    let mut cache = cache(100);
    load(&mut cache, key(0, 1000), 7, 1);
    let wanted: Vec<TileKey> = (0..10).map(|column| key(column, 1000)).collect();
    let first = cache.take_requests(&wanted);
    let columns: Vec<u32> = first.iter().map(|ticket| ticket.key.column).collect();
    assert_eq!(
        columns,
        vec![1, 2, 3, 4],
        "cached tile 0 skipped, then the free slots"
    );
    assert_eq!(first.len(), MAX_IN_FLIGHT);
    assert!(cache.take_requests(&wanted).is_empty(), "no free slot");
    assert_eq!(cache.take_requests(&[key(9, 2000)]), Vec::new());
    if let Some(ticket) = first.first().copied() {
        cache.failed(ticket);
    }
    // A failed tile waits for a change; the free slot goes to the next one.
    let next = cache.take_requests(&wanted);
    assert_eq!(
        next.iter().map(|t| t.key.column).collect::<Vec<_>>(),
        vec![5]
    );
}

#[test]
fn answers_for_an_older_revision_or_zoom_are_dropped() -> Result<(), String> {
    let mut cache = cache(100);
    let tickets = cache.take_requests(&[key(0, 1000), key(1, 1000)]);
    let (Some(first), Some(second)) = (tickets.first().copied(), tickets.get(1).copied()) else {
        return Err("two requests expected".into());
    };
    cache.mark_all_stale();
    assert_eq!(cache.insert(first, 1, 1), (false, Vec::new()));
    assert_eq!(cache.in_flight(), 1);
    assert_eq!(cache.draw(&key(0, 1000)), None);
    cache.set_scale(2000);
    assert!(!cache.insert(second, 2, 1).0);
    assert_eq!(cache.in_flight(), 0);
    // A new request for the current scale is answered.
    load(&mut cache, key(0, 2000), 3, 1);
    assert_eq!(cache.draw(&key(0, 2000)), Some(3));
    let stale_scale = Ticket {
        key: key(0, 1000),
        revision: 0,
    };
    assert!(!cache.insert(stale_scale, 4, 1).0);
    Ok(())
}

#[test]
fn changed_tiles_stay_on_screen_until_their_new_pixels_arrive() {
    let mut cache = cache(100);
    load(&mut cache, key(0, 1000), 1, 10);
    load(&mut cache, key(1, 1000), 2, 10);
    cache.mark_stale(&[key(1, 1000)]);
    assert_eq!(cache.draw(&key(1, 1000)), Some(2), "still drawn");
    let again = cache.take_requests(&[key(0, 1000), key(1, 1000)]);
    assert_eq!(
        again.iter().map(|t| t.key.column).collect::<Vec<_>>(),
        vec![1]
    );
    let dropped = again
        .first()
        .map_or_default(|ticket| cache.insert(*ticket, 5, 10).1);
    assert_eq!(dropped, vec![2], "the old image is freed");
    assert_eq!(cache.draw(&key(1, 1000)), Some(5));
    assert_eq!(cache.bytes(), 20);
    let mut cleared = cache.clear();
    cleared.sort_unstable();
    assert_eq!(cleared, vec![1, 5]);
    assert_eq!(cache.bytes(), 0);
}

#[test]
fn the_budget_evicts_the_least_recently_drawn_tiles() {
    let mut cache = cache(30);
    assert_eq!(cache.capacity(10), 3);
    for column in 0..3 {
        assert_eq!(
            load(&mut cache, key(column, 1000), column, 10),
            Vec::<u32>::new()
        );
    }
    // Tile 0 was drawn last, so tile 1 is the oldest.
    cache.draw(&key(0, 1000));
    assert_eq!(load(&mut cache, key(3, 1000), 3, 10), vec![1]);
    assert_eq!(cache.bytes(), 30);
    assert_eq!(cache.draw(&key(0, 1000)), Some(0));
    // A tile bigger than the budget keeps only itself.
    let dropped = load(&mut cache, key(4, 1000), 4, 50);
    assert_eq!(dropped.len(), 3);
    assert_eq!(cache.draw(&key(4, 1000)), Some(4));
}

#[test]
fn the_previous_zoom_stands_in_until_the_new_one_arrives() {
    let mut cache = cache(100);
    load(&mut cache, key(0, 1000), 1, 10);
    assert_eq!(
        cache.set_scale(2000),
        Vec::<u32>::new(),
        "kept as a stand-in"
    );
    assert_eq!(cache.stand_ins(), vec![(key(0, 1000), 1)]);
    assert!(!cache.has(&key(0, 2000)));
    load(&mut cache, key(0, 2000), 2, 10);
    // Another zoom: the tiles of 1000 are two steps old now.
    assert_eq!(cache.set_scale(3000), vec![1]);
    assert_eq!(cache.stand_ins(), vec![(key(0, 2000), 2)]);
    // Back to 2000: its tiles count again.
    assert_eq!(cache.set_scale(2000), Vec::<u32>::new());
    assert!(cache.has(&key(0, 2000)) && cache.stand_ins().is_empty());
    cache.set_scale(1000);
    assert_eq!(cache.drop_stand_ins(), vec![2]);
    assert_eq!(cache.bytes(), 0);
}

#[test]
fn failed_tiles_wait_for_a_change_and_a_fast_pinch_keeps_the_stand_ins() {
    let mut cache = cache(100);
    let tickets = cache.take_requests(&[key(0, 1000)]);
    for ticket in tickets {
        cache.failed(ticket);
    }
    assert_eq!(
        cache.take_requests(&[key(0, 1000)]),
        Vec::new(),
        "not in a loop"
    );
    cache.mark_all_stale();
    assert_eq!(
        cache.take_requests(&[key(0, 1000)]).len(),
        1,
        "asked again after a change"
    );
    let mut cache = cache_with_tile();
    // 1000 → 2000 → 3000 before any tile of 2000 arrived: 1000 still stands in.
    cache.set_scale(2000);
    assert_eq!(cache.set_scale(3000), Vec::<u32>::new());
    assert_eq!(cache.stand_ins(), vec![(key(0, 1000), 1)]);
    cache.ensure_budget(1000);
    assert_eq!(cache.capacity(10), 100);
}

fn cache_with_tile() -> TileCache<u32> {
    let mut cache = cache(100);
    load(&mut cache, key(0, 1000), 1, 10);
    cache
}
