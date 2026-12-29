use super::*;

#[cfg(feature = "profiler")]
#[test]
fn coalesced_signals_retain_the_earliest_until_drained() {
    for (first_source, later_source) in [
        (
            FrameRequestSource::NativeCallback,
            FrameRequestSource::LocalSchedule,
        ),
        (
            FrameRequestSource::LocalSchedule,
            FrameRequestSource::NativeCallback,
        ),
    ] {
        let signal = PlatformFrameSignal::new();
        let first =
            PlatformFrameSignal::capture(Instant::now).expect("profiling captures requests");
        assert_eq!(signal.take(), None);
        signal.record(first + Duration::from_millis(16), later_source);
        signal.record(first, first_source);
        signal.record(first + Duration::from_millis(32), later_source);
        assert_eq!(signal.take(), Some((first, first_source)));
        assert_eq!(signal.take(), None);
        let next = first + Duration::from_millis(48);
        signal.record(next, later_source);
        assert_eq!(signal.take(), Some((next, later_source)));
    }
}

#[cfg(not(feature = "profiler"))]
#[test]
fn disabled_profiling_does_not_capture_or_store_timestamps() {
    let captured = PlatformFrameSignal::capture(|| {
        panic!("profiler-disabled builds must not evaluate the capture closure");
    });
    assert_eq!(captured, None);
    let signal = PlatformFrameSignal::new();
    signal.record(Instant::now(), FrameRequestSource::LocalSchedule);
    assert_eq!(signal.take(), None);
}
