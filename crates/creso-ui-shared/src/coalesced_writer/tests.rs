use std::future::Future;
use std::pin::pin;
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Wake, Waker};
use std::thread::{self, Thread};
use std::time::Duration;

use super::CoalescedWriter;

struct ThreadWaker(Thread);

impl Wake for ThreadWaker {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }
}

/// Runs `future` to completion on the current thread.
fn block_on<F: Future>(future: F) -> F::Output {
    let waker = Waker::from(Arc::new(ThreadWaker(thread::current())));
    let mut cx = Context::from_waker(&waker);
    let mut future = pin!(future);
    loop {
        if let Poll::Ready(output) = future.as_mut().poll(&mut cx) {
            return output;
        }
        thread::park();
    }
}

type Saved = Arc<Mutex<Vec<u32>>>;

const TIMEOUT: Duration = Duration::from_secs(60);

/// A writer whose saves land in `saved`; every save first reports its value on `started` and
/// then waits for one message on `release`.
fn gated_writer() -> (
    CoalescedWriter<u32>,
    Saved,
    mpsc::Receiver<u32>,
    mpsc::Sender<()>,
) {
    let saved = Arc::new(Mutex::new(Vec::new()));
    let (started_tx, started_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel::<()>();
    let release_rx = Mutex::new(release_rx);
    let sink = Arc::clone(&saved);
    let (writer, run) = CoalescedWriter::new(move |value: u32| {
        let _ = started_tx.send(value);
        if let Ok(release) = release_rx.lock() {
            let _ = release.recv_timeout(TIMEOUT);
        }
        if let Ok(mut saved) = sink.lock() {
            saved.push(value);
        }
    });
    thread::spawn(move || block_on(run));
    (writer, saved, started_rx, release_tx)
}

fn saved_values(saved: &Saved) -> Vec<u32> {
    saved.lock().map_or_default(|values| values.clone())
}

#[test]
fn a_gated_older_save_cannot_overwrite_the_final_flush() -> Result<(), Box<dyn std::error::Error>> {
    let (writer, saved, started, release) = gated_writer();
    // The ordinary writer takes snapshot A and is held before it commits.
    writer.send(1).map_err(|_| "writer stopped")?;
    assert_eq!(started.recv_timeout(TIMEOUT)?, 1);

    // Quit hands over the final snapshot B while A is still being saved.
    let flushed = writer.flush(Some(2));
    assert!(flushed.is_empty() && !flushed.is_closed());

    release.send(())?;
    assert_eq!(started.recv_timeout(TIMEOUT)?, 2);
    release.send(())?;
    assert!(block_on(flushed.recv()).is_err(), "flush closes when done");
    assert_eq!(saved_values(&saved), vec![1, 2]);
    Ok(())
}

#[test]
fn a_flush_without_a_value_waits_for_pending_writes() -> Result<(), Box<dyn std::error::Error>> {
    let (writer, saved, started, release) = gated_writer();
    writer.send(1).map_err(|_| "writer stopped")?;
    assert_eq!(started.recv_timeout(TIMEOUT)?, 1);
    // Queued behind the running save; coalesced into one save with the flush.
    writer.send(2).map_err(|_| "writer stopped")?;
    writer.send(3).map_err(|_| "writer stopped")?;
    let flushed = writer.flush(None);

    release.send(())?;
    assert_eq!(started.recv_timeout(TIMEOUT)?, 3);
    release.send(())?;
    assert!(block_on(flushed.recv()).is_err());
    assert_eq!(saved_values(&saved), vec![1, 3]);
    Ok(())
}

#[test]
fn a_flush_value_replaces_older_queued_writes() -> Result<(), Box<dyn std::error::Error>> {
    let (writer, saved, started, release) = gated_writer();
    writer.send(1).map_err(|_| "writer stopped")?;
    assert_eq!(started.recv_timeout(TIMEOUT)?, 1);
    writer.send(2).map_err(|_| "writer stopped")?;
    let flushed = writer.flush(Some(9));

    release.send(())?;
    assert_eq!(started.recv_timeout(TIMEOUT)?, 9);
    release.send(())?;
    assert!(block_on(flushed.recv()).is_err());
    assert_eq!(saved_values(&saved), vec![1, 9]);
    Ok(())
}

#[test]
fn an_idle_flush_without_a_value_completes_without_saving() {
    let (writer, saved, _started, _release) = gated_writer();
    assert!(block_on(writer.flush(None).recv()).is_err());
    assert_eq!(saved_values(&saved), Vec::<u32>::new());
}

#[test]
fn a_stopped_writer_rejects_writes_and_closes_flushes() {
    let (writer, run) = CoalescedWriter::new(|_: u32| {});
    drop(run);
    assert!(writer.send(1).is_err());
    assert!(writer.flush(Some(1)).is_closed());
}
