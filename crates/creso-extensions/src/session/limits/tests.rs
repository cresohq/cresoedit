use super::*;

fn at(start: Instant, millis: u64) -> Instant {
    start + Duration::from_millis(millis)
}

#[test]
fn a_quiet_extension_is_never_limited() {
    let start = Instant::now();
    let mut limits = Limits::default();
    for second in 0..30 {
        for _ in 0..MAX_REFRESHES_PER_SECOND {
            assert_eq!(limits.refresh(at(start, second * 1000)).0, Verdict::Allow);
        }
    }
}

#[test]
fn a_burst_is_dropped_and_logged_once() {
    let start = Instant::now();
    let mut limits = Limits::default();
    let mut logs = 0;
    let mut dropped = 0;
    // 1000 requests within 100 ms.
    for index in 0..1000 {
        let (verdict, text) = limits.refresh(at(start, index / 10));
        dropped += usize::from(verdict == Verdict::Drop);
        logs += usize::from(text.is_some());
    }
    assert_eq!(dropped, 1000 - 20);
    assert_eq!(logs, 1);
    // The next entry waits for the interval and counts what was dropped meanwhile.
    for _ in 0..30 {
        let (_, text) = limits.refresh(at(start, 1500));
        assert!(text.is_none());
    }
    let later = start + LOG_INTERVAL + Duration::from_secs(1);
    let logged = (0..30).filter_map(|_| limits.refresh(later).1).count();
    assert_eq!(logged, 1);
}

#[test]
fn a_sustained_flood_stops_the_session() {
    let start = Instant::now();
    let mut limits = Limits::default();
    let mut stopped = None;
    for tick in 0..800 {
        if limits.refresh(at(start, tick * 25)).0 == Verdict::Stop {
            stopped = Some(tick * 25);
            break;
        }
    }
    let stopped = stopped.unwrap_or(0);
    assert!(
        (10_000..=11_100).contains(&stopped),
        "stopped after {stopped} ms"
    );
}

#[test]
fn a_pause_resets_the_flood() {
    let start = Instant::now();
    let mut limits = Limits::default();
    // 9 s of flood, 3 s of silence, another 9 s of flood.
    for tick in 0..360 {
        assert_ne!(limits.refresh(at(start, tick * 25)).0, Verdict::Stop);
    }
    for tick in 0..360 {
        assert_ne!(
            limits.refresh(at(start, 12_000 + tick * 25)).0,
            Verdict::Stop
        );
    }
}

#[test]
fn effects_have_their_own_rate() {
    let start = Instant::now();
    let mut limits = Limits::default();
    for _ in 0..MAX_EFFECTS_PER_SECOND {
        assert_eq!(limits.effect(start).0, Verdict::Allow);
    }
    assert_eq!(limits.effect(start).0, Verdict::Drop);
    assert_eq!(limits.refresh(start).0, Verdict::Allow);
}

#[test]
fn oversized_replies_are_logged_once_per_interval() {
    let start = Instant::now();
    let mut limits = Limits::default();
    assert!(limits.oversized_reply(start).is_some());
    assert!(limits.oversized_reply(at(start, 1000)).is_none());
    assert!(limits.oversized_reply(start + LOG_INTERVAL).is_some());
}

#[test]
fn notifications_have_a_rate_and_a_size() {
    let start = Instant::now();
    let mut limits = Limits::default();
    let (verdict, text) = limits.notification(MAX_NOTIFY + 1, start);
    assert_eq!(verdict, Verdict::Drop);
    assert!(text.is_some());
    let later = at(start, 2_000);
    let allowed = (0..MAX_NOTIFY_RATE * 2)
        .filter(|_| limits.notification(10, later).0 == Verdict::Allow)
        .count();
    assert_eq!(allowed, MAX_NOTIFY_RATE as usize);
    // Other messages are not affected.
    assert_eq!(limits.refresh(later).0, Verdict::Allow);
}
