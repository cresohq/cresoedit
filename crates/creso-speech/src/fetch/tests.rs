use std::error::Error;
use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::TcpListener;
use std::path::Path;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use sha2::{Digest as _, Sha256};

use super::{Expected, fetch_with_stall_timeout, file_matches};
use crate::download::SpeechError;

type TestResult = Result<(), Box<dyn Error>>;
type MagicCheck = fn([u8; 4]) -> bool;

/// Little-endian "ggml" as Whisper files start with it.
const MAGIC: [u8; 4] = [0x6c, 0x6d, 0x67, 0x67];
const STALL: Duration = Duration::from_millis(300);

/// How the local test server ends the response body.
#[derive(Clone, Copy)]
enum Ending {
    /// Sends every piece.
    Complete,
    /// Closes the connection before piece `n`.
    CloseBefore(usize),
    /// Sends nothing more before piece `n` until the client gives up.
    StallBefore(usize),
}

struct Script {
    body: Vec<u8>,
    pieces: usize,
    gap: Duration,
    ending: Ending,
}

fn body() -> Vec<u8> {
    MAGIC
        .iter()
        .copied()
        .chain((0..4_000_u32).filter_map(|i| u8::try_from(i % 251).ok()))
        .collect()
}

fn sha256_hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn ggml_magic(bytes: [u8; 4]) -> bool {
    bytes == MAGIC
}

/// Serves one request on a local port according to `script` and returns its URL.
fn serve(script: Script) -> Result<(String, JoinHandle<()>), Box<dyn Error>> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let url = format!("http://{}/model.bin", listener.local_addr()?);
    let server = thread::spawn(move || {
        let Ok((stream, _)) = listener.accept() else {
            return;
        };
        let mut reader = BufReader::new(&stream);
        let mut line = String::new();
        while reader.read_line(&mut line).is_ok_and(|read| read > 2) {
            line.clear();
        }
        let mut stream = &stream;
        let head = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n",
            script.body.len()
        );
        if stream.write_all(head.as_bytes()).is_err() {
            return;
        }
        let piece_len = script.body.len().div_ceil(script.pieces.max(1));
        for (index, piece) in script.body.chunks(piece_len.max(1)).enumerate() {
            match script.ending {
                Ending::CloseBefore(n) if n == index => return,
                Ending::StallBefore(n) if n == index => {
                    // Wait until the client hangs up (or the test would hang).
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
                    let _ = stream.read(&mut [0_u8; 1]);
                    return;
                }
                _ => {}
            }
            thread::sleep(script.gap);
            if stream
                .write_all(piece)
                .and_then(|()| stream.flush())
                .is_err()
            {
                return;
            }
        }
    });
    Ok((url, server))
}

fn fetch(url: &str, dest: &Path, expected: &Expected<'_>) -> Result<(), SpeechError> {
    fetch_with_stall_timeout(
        &ureq::Agent::new_with_defaults(),
        url,
        dest,
        expected,
        STALL,
    )
}

fn dir_entries(dir: &Path) -> Result<Vec<String>, Box<dyn Error>> {
    let mut names = std::fs::read_dir(dir)?
        .map(|entry| entry.map(|entry| entry.file_name().to_string_lossy().into_owned()))
        .collect::<Result<Vec<_>, _>>()?;
    names.sort();
    Ok(names)
}

fn join(server: JoinHandle<()>) -> Result<(), Box<dyn Error>> {
    server.join().map_err(|_| "server thread panicked".into())
}

#[test]
fn slow_download_that_keeps_receiving_data_finishes() -> TestResult {
    let body = body();
    let sha = sha256_hex(&body);
    let gap = Duration::from_millis(100);
    let (url, server) = serve(Script {
        body: body.clone(),
        pieces: 12,
        gap,
        ending: Ending::Complete,
    })?;
    let dir = tempfile::tempdir()?;
    let dest = dir.path().join("model.bin");
    let expected = Expected {
        bytes: body.len() as u64,
        sha256: &sha,
        magic: Some(ggml_magic),
    };

    let started = Instant::now();
    fetch(&url, &dest, &expected)?;
    join(server)?;

    // Regression: the whole download took several stall timeouts and still finished.
    assert!(started.elapsed() > STALL * 3);
    assert_eq!(std::fs::read(&dest)?, body);
    assert_eq!(dir_entries(dir.path())?, ["model.bin"]);
    assert!(file_matches(&dest, &expected)?);
    Ok(())
}

#[test]
fn stalled_download_fails_in_bounded_time_and_leaves_no_file() -> TestResult {
    let body = body();
    let sha = sha256_hex(&body);
    let (url, server) = serve(Script {
        body: body.clone(),
        pieces: 8,
        gap: Duration::ZERO,
        ending: Ending::StallBefore(3),
    })?;
    let dir = tempfile::tempdir()?;
    let dest = dir.path().join("model.bin");
    let expected = Expected {
        bytes: body.len() as u64,
        sha256: &sha,
        magic: None,
    };

    let started = Instant::now();
    let result = fetch(&url, &dest, &expected);
    let elapsed = started.elapsed();
    join(server)?;

    assert!(matches!(result, Err(SpeechError::Io(_))), "{result:?}");
    assert!(elapsed < Duration::from_secs(5), "{elapsed:?}");
    assert_eq!(dir_entries(dir.path())?, Vec::<String>::new());
    Ok(())
}

#[test]
fn dropped_connection_fails_and_leaves_no_file() -> TestResult {
    let body = body();
    let sha = sha256_hex(&body);
    let (url, server) = serve(Script {
        body: body.clone(),
        pieces: 8,
        gap: Duration::ZERO,
        ending: Ending::CloseBefore(3),
    })?;
    let dir = tempfile::tempdir()?;
    let dest = dir.path().join("model.bin");
    let expected = Expected {
        bytes: body.len() as u64,
        sha256: &sha,
        magic: None,
    };

    let result = fetch(&url, &dest, &expected);
    join(server)?;

    assert!(result.is_err());
    assert_eq!(dir_entries(dir.path())?, Vec::<String>::new());
    Ok(())
}

#[test]
fn checksum_and_magic_failures_leave_no_file() -> TestResult {
    let body = body();
    let right_sha = sha256_hex(&body);
    let wrong_sha = sha256_hex(b"something else");
    let cases: [(&str, Option<MagicCheck>); 2] =
        [(&wrong_sha, None), (&right_sha, Some(|_| false))];
    for (sha, magic) in cases {
        let (url, server) = serve(Script {
            body: body.clone(),
            pieces: 1,
            gap: Duration::ZERO,
            ending: Ending::Complete,
        })?;
        let dir = tempfile::tempdir()?;
        let dest = dir.path().join("model.bin");
        let expected = Expected {
            bytes: body.len() as u64,
            sha256: sha,
            magic,
        };

        let result = fetch(&url, &dest, &expected);
        join(server)?;

        assert!(matches!(result, Err(SpeechError::Invalid(_))), "{result:?}");
        assert_eq!(dir_entries(dir.path())?, Vec::<String>::new());
    }
    Ok(())
}

#[test]
fn two_downloads_of_the_same_file_do_not_share_a_partial_file() -> TestResult {
    let body = body();
    let sha = sha256_hex(&body);
    let dir = tempfile::tempdir()?;
    let dest = dir.path().join("model.bin");

    let mut runs = Vec::new();
    for _ in 0..2 {
        let (url, server) = serve(Script {
            body: body.clone(),
            pieces: 6,
            gap: Duration::from_millis(40),
            ending: Ending::Complete,
        })?;
        let dest = dest.clone();
        let sha = sha.clone();
        let len = body.len() as u64;
        let client = thread::spawn(move || {
            let expected = Expected {
                bytes: len,
                sha256: &sha,
                magic: Some(ggml_magic),
            };
            fetch(&url, &dest, &expected).map_err(|err| err.to_string())
        });
        runs.push((client, server));
    }
    for (client, server) in runs {
        client.join().map_err(|_| "client thread panicked")??;
        join(server)?;
    }

    assert_eq!(std::fs::read(&dest)?, body);
    assert_eq!(dir_entries(dir.path())?, ["model.bin"]);
    Ok(())
}

#[test]
fn file_matches_checks_presence_size_and_content() -> TestResult {
    let body = body();
    let sha = sha256_hex(&body);
    let expected = Expected {
        bytes: body.len() as u64,
        sha256: &sha,
        magic: Some(ggml_magic),
    };
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("model.bin");
    assert!(!file_matches(&path, &expected)?);

    std::fs::write(&path, &body)?;
    assert!(file_matches(&path, &expected)?);

    let mut corrupt = body.clone();
    if let Some(last) = corrupt.last_mut() {
        *last ^= 1;
    }
    std::fs::write(&path, &corrupt)?;
    assert!(!file_matches(&path, &expected)?);

    std::fs::write(&path, body.get(..100).unwrap_or_default())?;
    assert!(!file_matches(&path, &expected)?);
    Ok(())
}
