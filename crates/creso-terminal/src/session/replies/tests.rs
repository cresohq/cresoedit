use std::io::{self, Write};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::ReplyDispatcher;

/// Mock PTY writer that blocks on the first write until released, then records all bytes.
struct BlockingWriter {
    started_tx: Option<mpsc::Sender<()>>,
    release_rx: mpsc::Receiver<()>,
    written: Arc<Mutex<Vec<u8>>>,
}

impl Write for BlockingWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if let Some(started_tx) = self.started_tx.take() {
            let _ = started_tx.send(());
            let _ = self.release_rx.recv();
        }
        if let Ok(mut guard) = self.written.lock() {
            guard.extend_from_slice(buf);
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn idle_dispatcher_does_not_spawn_until_first_reply() {
    let sink: Arc<Mutex<Box<dyn Write + Send>>> = Arc::new(Mutex::new(Box::new(Vec::<u8>::new())));
    let mut dispatcher = ReplyDispatcher::new(Arc::downgrade(&sink));
    assert!(!dispatcher.send(Vec::new()));
    assert!(dispatcher.sender.is_none());
}

#[test]
fn drops_excess_replies_without_blocking_when_writer_is_stalled() {
    let (started_tx, started_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let written = Arc::new(Mutex::new(Vec::new()));
    let writer: Arc<Mutex<Box<dyn Write + Send>>> =
        Arc::new(Mutex::new(Box::new(BlockingWriter {
            started_tx: Some(started_tx),
            release_rx,
            written: Arc::clone(&written),
        })));

    let mut dispatcher = ReplyDispatcher::with_capacity(Arc::downgrade(&writer), 2);
    // First send spawns the worker and blocks inside `write`.
    assert!(dispatcher.send(b"1".to_vec()));
    assert_eq!(
        started_rx.recv_timeout(Duration::from_secs(30)),
        Ok(()),
        "reply thread never started writing"
    );

    // Fill the 2-slot bounded channel, then verify the next send drops immediately.
    assert!(dispatcher.send(b"2".to_vec()));
    assert!(dispatcher.send(b"3".to_vec()));
    let start = Instant::now();
    assert!(!dispatcher.send(b"4".to_vec()));
    assert!(start.elapsed() < Duration::from_millis(200));

    // Unblock the writer and confirm the accepted replies arrive in order while "4" was dropped.
    let _ = release_tx.send(());
    drop(dispatcher);

    let deadline = Instant::now() + Duration::from_secs(30);
    while Instant::now() < deadline {
        if let Ok(guard) = written.lock()
            && *guard == b"123"
        {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let final_bytes = written.lock().map_or_default(|g| g.clone());
    assert_eq!(final_bytes, b"123");
}

#[test]
fn stops_gracefully_after_session_writer_drops() {
    // Dropping before the first reply disables without spawning a thread.
    let sink: Arc<Mutex<Box<dyn Write + Send>>> = Arc::new(Mutex::new(Box::new(Vec::<u8>::new())));
    let mut idle_dispatcher = ReplyDispatcher::with_capacity(Arc::downgrade(&sink), 1);
    drop(sink);
    assert!(!idle_dispatcher.send(b"\x1b[0n".to_vec()));
    assert!(idle_dispatcher.sender.is_none());
    assert!(idle_dispatcher.disabled);

    // Dropping after the worker is running causes it to exit and disable the dispatcher.
    let live: Arc<Mutex<Box<dyn Write + Send>>> = Arc::new(Mutex::new(Box::new(Vec::<u8>::new())));
    let mut active_dispatcher = ReplyDispatcher::with_capacity(Arc::downgrade(&live), 1);
    assert!(active_dispatcher.send(b"\x1b[0n".to_vec()));
    drop(live);

    let deadline = Instant::now() + Duration::from_secs(30);
    while Instant::now() < deadline {
        if !active_dispatcher.send(b"\x1b[0n".to_vec()) && active_dispatcher.disabled {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(
        active_dispatcher.disabled,
        "dispatcher should disable itself after writer drops"
    );
}
