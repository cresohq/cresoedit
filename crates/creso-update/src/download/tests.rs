use super::*;

#[test]
fn copies_and_hashes_exactly_the_announced_size() -> Result<(), UpdateError> {
    let data = vec![7_u8; CHUNK * 2 + 123];
    let mut out = Vec::new();
    let digest = copy_hashed(data.as_slice(), &mut out, data.len() as u64)?;
    assert_eq!(out, data);

    let mut hasher = Hasher::default();
    hasher.update(&data);
    assert_eq!(digest, hasher.finish());
    Ok(())
}

#[test]
fn a_shorter_or_longer_download_is_rejected() {
    let data = [1_u8; 100];
    for expected in [99, 101, 0] {
        let result = copy_hashed(data.as_slice(), Vec::new(), expected);
        assert!(
            matches!(result, Err(UpdateError::SizeMismatch)),
            "{expected}"
        );
    }
}

/// How the local test server sends the package body.
#[derive(Clone, Copy)]
enum Pace {
    /// `chunks` pieces of `CHUNK_LEN` bytes, one every `gap`.
    Steady { chunks: usize, gap: Duration },
    /// One piece, then nothing until the client gives up.
    StallAfterFirstChunk,
}

const CHUNK_LEN: usize = 100;

/// Serves one request on a local port with the given pace and returns its URL, the body size
/// the response announces, and the server thread.
fn serve_slowly(
    pace: Pace,
) -> Result<(String, u64, std::thread::JoinHandle<()>), Box<dyn std::error::Error>> {
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0")?;
    let url = format!("http://{}/package", listener.local_addr()?);
    let chunks = match pace {
        Pace::Steady { chunks, .. } => chunks,
        Pace::StallAfterFirstChunk => 10,
    };
    let size = (chunks * CHUNK_LEN) as u64;
    let server = std::thread::spawn(move || {
        let Ok((stream, _)) = listener.accept() else {
            return;
        };
        let mut reader = BufReader::new(&stream);
        let mut line = String::new();
        while reader.read_line(&mut line).is_ok_and(|read| read > 2) {
            line.clear();
        }
        let mut stream = &stream;
        let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {size}\r\n\r\n");
        if stream.write_all(head.as_bytes()).is_err() {
            return;
        }
        let piece = [9_u8; CHUNK_LEN];
        match pace {
            Pace::Steady { chunks, gap } => {
                for _ in 0..chunks {
                    std::thread::sleep(gap);
                    if stream
                        .write_all(&piece)
                        .and_then(|()| stream.flush())
                        .is_err()
                    {
                        return;
                    }
                }
            }
            Pace::StallAfterFirstChunk => {
                if stream.write_all(&piece).is_err() {
                    return;
                }
                // Keep the connection open without sending until the client hangs up.
                let mut rest = [0_u8; 1];
                let _ = stream.read(&mut rest);
            }
        }
    });
    Ok((url, size, server))
}

/// An agent for the plain HTTP test server whose own total deadline is far shorter than the
/// download takes, like the deadline that used to abort slow downloads.
fn test_agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_millis(300)))
        .build()
        .into()
}

#[test]
fn a_slow_download_that_keeps_receiving_data_finishes() -> Result<(), Box<dyn std::error::Error>> {
    let pace = Pace::Steady {
        chunks: 10,
        gap: Duration::from_millis(100),
    };
    let (url, size, server) = serve_slowly(pace)?;
    let dir = tempfile::tempdir()?;
    let dest = dir.path().join("package");
    let asset = Asset {
        name: "package".into(),
        url,
        size,
    };

    let started = std::time::Instant::now();
    let digest = download_with_stall_timeout(&test_agent(), &asset, &dest, Duration::from_secs(2))?;
    assert!(started.elapsed() >= Duration::from_millis(900));
    let _ = server.join();

    let data = fs::read(&dest)?;
    assert_eq!(data, vec![9_u8; CHUNK_LEN * 10]);
    let mut hasher = Hasher::default();
    hasher.update(&data);
    assert_eq!(digest, hasher.finish());
    Ok(())
}

#[test]
fn a_stalled_download_fails_and_removes_the_partial_file() -> Result<(), Box<dyn std::error::Error>>
{
    let (url, size, server) = serve_slowly(Pace::StallAfterFirstChunk)?;
    let dir = tempfile::tempdir()?;
    let dest = dir.path().join("package");
    let asset = Asset {
        name: "package".into(),
        url,
        size,
    };

    let started = std::time::Instant::now();
    let result =
        download_with_stall_timeout(&test_agent(), &asset, &dest, Duration::from_millis(300));
    assert!(result.is_err(), "{result:?}");
    assert!(started.elapsed() < Duration::from_secs(10));
    assert!(!dest.exists());
    let _ = server.join();
    Ok(())
}
