use std::sync::Arc;
use std::sync::mpsc::sync_channel;
use std::time::Duration;

use super::{AudioProgress, PipeSource, read_chunks};

#[test]
fn reads_little_endian_stereo_frames_and_drops_a_partial_one() {
    // Two whole frames (8 bytes) plus 3 stray bytes.
    let bytes = [1_u8, 0, 2, 0, 0xff, 0xff, 4, 0, 9, 9, 9];
    let (tx, rx) = sync_channel(4);
    read_chunks(bytes.as_slice(), &tx);
    drop(tx);
    let chunks: Vec<Vec<i16>> = rx.iter().collect();
    assert_eq!(chunks, vec![vec![1, 2, -1, 4]]);
}

#[test]
fn counts_only_real_samples_and_keeps_channels_in_step() {
    let (tx, rx) = sync_channel(4);
    let progress = Arc::new(AudioProgress::default());
    let mut source = PipeSource::new(rx, Arc::clone(&progress));
    // Underrun: a whole silent frame, not counted.
    assert_eq!(source.next(), Some(0));
    assert_eq!(source.next(), Some(0));
    assert_eq!(progress.played(), Duration::ZERO);
    let _ = tx.send(vec![5, 6, 7, 8]);
    let played: Vec<i16> = source.by_ref().take(4).collect();
    assert_eq!(played, vec![5, 6, 7, 8]);
    assert_eq!(
        progress.played(),
        Duration::from_nanos(2 * 1_000_000_000 / 48_000)
    );
    drop(tx);
    assert_eq!(source.next(), None);
    assert!(progress.finished());
}
