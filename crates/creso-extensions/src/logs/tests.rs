use super::{
    LogKind, MAX_EVENTS, MAX_LINE, MAX_STDERR_LINES, clear, drain_stderr, entries, format, record,
    record_error,
};
use crate::ExtensionError;

#[test]
fn stderr_lines_and_events_are_bounded_separately() {
    let id = "test.bounded-log";
    clear(id);
    for line in 0..MAX_STDERR_LINES + 20 {
        record(id, LogKind::Stderr, &format!("line {line}"));
    }
    for event in 0..MAX_EVENTS + 5 {
        record(id, LogKind::Error, &format!("error {event}"));
    }
    let log = entries(id);
    let stderr: Vec<_> = log.iter().filter(|e| e.kind == LogKind::Stderr).collect();
    let events: Vec<_> = log.iter().filter(|e| e.kind == LogKind::Error).collect();
    assert_eq!(stderr.len(), MAX_STDERR_LINES);
    assert_eq!(events.len(), MAX_EVENTS);
    // The oldest entries went first.
    assert_eq!(stderr.first().map(|e| e.text.as_str()), Some("line 20"));
    assert_eq!(events.first().map(|e| e.text.as_str()), Some("error 5"));
    // Many stderr lines never push errors out, and the merged log keeps the recording order.
    assert_eq!(log.last().map(|e| e.text.as_str()), Some("error 104"));
    clear(id);
    assert_eq!(entries(id).len(), 0);
}

#[test]
fn long_lines_are_cut_on_a_character_boundary() {
    let id = "test.long-line-log";
    clear(id);
    record(id, LogKind::Stderr, &"ä".repeat(MAX_LINE));
    record(id, LogKind::Stderr, "bell\u{7} here\r\n");
    let log = entries(id);
    let first = log.first().map_or_default(|e| e.text.clone());
    assert!(first.len() <= MAX_LINE + '…'.len_utf8());
    assert!(first.ends_with('…'));
    assert_eq!(log.get(1).map(|e| e.text.as_str()), Some("bell  here"));
    clear(id);
}

#[test]
fn errors_are_classified() {
    let id = "test.classified-log";
    clear(id);
    record_error(id, &ExtensionError::Timeout);
    record_error(id, &ExtensionError::Stopped);
    record_error(id, &ExtensionError::InvalidResponse);
    record_error(id, &ExtensionError::Cancelled);
    let kinds: Vec<_> = entries(id).iter().map(|entry| entry.kind).collect();
    assert_eq!(kinds, [LogKind::Timeout, LogKind::Crash, LogKind::Error]);
    let text = format(&entries(id));
    assert!(text.contains("timeout: The extension did not respond in time\n"));
    assert_eq!(text.lines().count(), 3);
    clear(id);
}

#[test]
fn stderr_streams_and_buffers_become_lines() {
    let id = "test.stream-log";
    clear(id);
    let mut input = b"first\nsecond\n".to_vec();
    input.extend(std::iter::repeat_n(b'x', 70 * 1024));
    input.extend(b"\nafter long\nlast without newline");
    drain_stderr(id, input.as_slice());
    let texts: Vec<_> = entries(id).into_iter().map(|e| e.text).collect();
    assert_eq!(
        texts,
        [
            "first",
            "second",
            "(a line longer than 64 KiB was left out)",
            "after long",
            "last without newline"
        ]
    );
    clear(id);
}
