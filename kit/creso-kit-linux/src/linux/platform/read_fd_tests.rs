use super::{PIPE_READ_TIMEOUT, read_fd_with_timeout};
use std::io::Write as _;
use std::time::Duration;

#[test]
fn reads_data_written_before_close() {
    let mut pipe = filedescriptor::Pipe::new().unwrap();
    pipe.write.write_all(b"hello clipboard").unwrap();
    drop(pipe.write);

    let bytes = read_fd_with_timeout(pipe.read, PIPE_READ_TIMEOUT).unwrap();
    assert_eq!(bytes, b"hello clipboard");
}

#[test]
fn returns_empty_when_writer_closes_without_writing() {
    let pipe = filedescriptor::Pipe::new().unwrap();
    drop(pipe.write);

    let bytes = read_fd_with_timeout(pipe.read, PIPE_READ_TIMEOUT).unwrap();
    assert!(bytes.is_empty());
}

#[test]
fn times_out_when_writer_never_writes() {
    let pipe = filedescriptor::Pipe::new().unwrap();
    let _open_writer = pipe.write;

    let err = read_fd_with_timeout(pipe.read, Duration::from_millis(50)).unwrap_err();
    assert!(
        err.to_string().contains("timed out"),
        "unexpected error: {err}"
    );
}

#[test]
fn times_out_when_writer_stalls_after_partial_write() {
    let mut pipe = filedescriptor::Pipe::new().unwrap();
    pipe.write.write_all(b"partial").unwrap();
    let _open_writer = pipe.write;

    let err = read_fd_with_timeout(pipe.read, Duration::from_millis(50)).unwrap_err();
    assert!(
        err.to_string().contains("timed out"),
        "unexpected error: {err}"
    );
}

#[test]
fn slow_writer_resets_deadline_between_chunks() {
    let pipe = filedescriptor::Pipe::new().unwrap();
    let chunks = 12;
    let gap = Duration::from_millis(40);
    let timeout = Duration::from_millis(400);

    let writer = std::thread::spawn({
        let mut write = pipe.write;
        move || {
            for _ in 0..chunks {
                std::thread::sleep(gap);
                write.write_all(&[b'x'; 1000]).unwrap();
            }
        }
    });
    // The total transfer (~480ms) exceeds the timeout; this only
    // passes because the timeout is re-armed per chunk.
    let bytes = read_fd_with_timeout(pipe.read, timeout).unwrap();
    writer.join().unwrap();
    assert_eq!(bytes, vec![b'x'; 1000 * chunks]);
}

#[test]
fn reads_payload_larger_than_pipe_capacity() {
    let pipe = filedescriptor::Pipe::new().unwrap();
    // Exceeds the 64 KiB pipe capacity, forcing the writer to block.
    let payload = vec![b'z'; 1024 * 1024];

    let writer = std::thread::spawn({
        let mut write = pipe.write;
        let payload = payload.clone();
        move || write.write_all(&payload).unwrap()
    });
    let bytes = read_fd_with_timeout(pipe.read, PIPE_READ_TIMEOUT).unwrap();
    writer.join().unwrap();
    assert_eq!(bytes, payload);
}
