use std::error::Error;
use std::io::{self, Write};
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};

use super::{FLUSH_TIMEOUT, MAX_WAITING_LINES, write_in_background};

/// A disk that keeps what it gets.
#[derive(Clone, Default)]
struct Disk(Arc<Mutex<Vec<u8>>>);

impl Disk {
    fn text(&self) -> Result<String, std::string::FromUtf8Error> {
        String::from_utf8(
            self.0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone(),
        )
    }
}

impl Write for Disk {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// A disk that is stuck in its first write until the test lets it go on.
struct StuckDisk {
    disk: Disk,
    started: Sender<()>,
    go_on: Receiver<()>,
}

impl Write for StuckDisk {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        // Both ends are gone after the first line.
        let _ = self.started.send(());
        let _ = self.go_on.recv();
        self.disk.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn a_burst_up_to_the_limit_is_written_completely_and_in_order() -> Result<(), Box<dyn Error>> {
    let disk = Disk::default();
    let (started, first_write) = channel();
    let (go_on, wait) = channel();
    let (log, guard) = write_in_background(StuckDisk {
        disk: disk.clone(),
        started,
        go_on: wait,
    })?;

    (&log).write_all(b"first\n")?;
    first_write.recv()?;
    let mut expected = String::from("first\n");
    for number in 0..MAX_WAITING_LINES {
        let line = format!("{number}\n");
        (&log).write_all(line.as_bytes())?;
        expected.push_str(&line);
    }
    (&log).write_all(b"one too many\n")?;
    drop(first_write);
    drop(go_on);
    // Only the test's own wait for the disk, so a slow machine cannot run into the guard's limit.
    while log.waiting.load(Ordering::Relaxed) > 0 {
        std::thread::yield_now();
    }
    // There is room again.
    (&log).write_all(b"last\n")?;
    expected.push_str("last\n");
    drop(guard);

    assert!(
        disk.text()? == expected,
        "lines are missing or out of order"
    );
    Ok(())
}

#[test]
fn a_failed_write_loses_only_its_own_line() -> Result<(), Box<dyn Error>> {
    struct FullOnce(Disk, bool);
    impl Write for FullOnce {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            if std::mem::replace(&mut self.1, false) {
                return Err(io::ErrorKind::StorageFull.into());
            }
            self.0.write(bytes)
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    let disk = Disk::default();
    let (log, guard) = write_in_background(FullOnce(disk.clone(), true))?;
    (&log).write_all(b"lost\n")?;
    (&log).write_all(b"kept\n")?;
    drop(guard);
    assert_eq!(disk.text()?, "kept\n");
    Ok(())
}

#[test]
fn a_stuck_disk_does_not_keep_the_app_from_ending() -> Result<(), Box<dyn Error>> {
    let (started, first_write) = channel();
    let (go_on, wait) = channel();
    let (log, guard) = write_in_background(StuckDisk {
        disk: Disk::default(),
        started,
        go_on: wait,
    })?;
    (&log).write_all(b"stuck\n")?;
    first_write.recv()?;

    let (ended, end) = channel();
    std::thread::spawn(move || {
        drop(guard);
        // Nobody listens any more when the test has failed.
        let _ = ended.send(());
    });
    end.recv_timeout(FLUSH_TIMEOUT * 20)?;
    drop(go_on);
    Ok(())
}
