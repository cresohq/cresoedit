//! Offline tests: a local HTTP server plays the release host.

use std::collections::HashMap;
use std::error::Error;
use std::fmt::Write as _;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::thread::JoinHandle;

use super::*;
use crate::checksum::Hasher;
use crate::release::Asset;

mod signed;

type TestResult = Result<(), Box<dyn Error>>;

const NAME: &str = "cresoedit-2.3.0-linux-x86_64.tar.gz";

/// What the local server answers for one path: status and body.
type Routes = HashMap<&'static str, (u16, Vec<u8>)>;

/// Serves `requests` requests on a local port and returns its base URL.
fn serve(routes: Routes, requests: usize) -> Result<(String, JoinHandle<()>), Box<dyn Error>> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let base = format!("http://{}", listener.local_addr()?);
    let server = std::thread::spawn(move || {
        for _ in 0..requests {
            let Ok((stream, _)) = listener.accept() else {
                return;
            };
            let mut reader = BufReader::new(&stream);
            let mut request = String::new();
            if reader.read_line(&mut request).is_err() {
                return;
            }
            let mut line = String::new();
            while reader.read_line(&mut line).is_ok_and(|read| read > 2) {
                line.clear();
            }
            let path = request.split_whitespace().nth(1).unwrap_or_default();
            let (status, body) = routes
                .get(path)
                .cloned()
                .unwrap_or_else(|| (404, b"not found".to_vec()));
            let head = format!(
                "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let mut stream = &stream;
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(&body);
            let _ = stream.flush();
        }
    });
    Ok((base, server))
}

/// A plain HTTP agent for the local server; the real one only speaks HTTPS.
fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .http_status_as_error(true)
        .build()
        .into()
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Hasher::default();
    hasher.update(bytes);
    hasher.finish().iter().fold(String::new(), |mut hex, byte| {
        let _ = write!(hex, "{byte:02x}");
        hex
    })
}

fn payload() -> Vec<u8> {
    (0..=255_u8).cycle().take(10_000).collect()
}

fn package(base: &str, size: u64) -> Package {
    Package {
        asset: Asset {
            name: NAME.to_owned(),
            url: format!("{base}/package"),
            size,
        },
        checksum_url: format!("{base}/package.sha256"),
        signature_url: None,
    }
}

/// The result of a verified download, and the destination file's content afterwards.
type Outcome = (Result<(), UpdateError>, Option<Vec<u8>>);

/// Runs one verified download against the local server and returns the result and the
/// destination file's content afterwards, if it is still there.
fn run(
    package_body: Option<Vec<u8>>,
    checksum: (u16, String),
    announced: u64,
) -> Result<Outcome, Box<dyn Error>> {
    let mut routes = Routes::new();
    routes.insert("/package.sha256", (checksum.0, checksum.1.into_bytes()));
    if let Some(body) = package_body {
        routes.insert("/package", (200, body));
    }
    // A request that never comes leaves the detached server thread waiting; the test ends anyway.
    let (base, _server) = serve(routes, 2)?;
    let dir = tempfile::tempdir()?;
    let dest = dir.path().join(NAME);
    let result = fetch_verified_with(&agent(), &package(&base, announced), &dest, None);
    let kept = std::fs::read(&dest).ok();
    Ok((result, kept))
}

#[test]
fn an_intact_download_is_kept() -> TestResult {
    let data = payload();
    let checksum = format!("{}  {NAME}\n", sha256_hex(&data));
    let (result, kept) = run(Some(data.clone()), (200, checksum), data.len() as u64)?;
    result?;
    assert_eq!(kept, Some(data));
    Ok(())
}

#[test]
fn a_damaged_download_fails_verification_and_is_removed() -> TestResult {
    let data = payload();
    let checksum = format!("{}  {NAME}\n", sha256_hex(&data));
    let mut damaged = data.clone();
    if let Some(byte) = damaged.get_mut(5_000) {
        *byte ^= 0xff;
    }
    let (result, kept) = run(Some(damaged), (200, checksum), data.len() as u64)?;
    assert!(
        matches!(result, Err(UpdateError::ChecksumMismatch)),
        "{result:?}"
    );
    assert_eq!(kept, None);
    Ok(())
}

#[test]
fn a_truncated_or_oversized_download_is_removed() -> TestResult {
    let data = payload();
    let checksum = format!("{}  {NAME}\n", sha256_hex(&data));
    let short = data.get(..data.len() - 1).unwrap_or_default().to_vec();
    let mut long = data.clone();
    long.push(0);
    for body in [short, long] {
        let (result, kept) = run(Some(body), (200, checksum.clone()), data.len() as u64)?;
        assert!(
            matches!(result, Err(UpdateError::SizeMismatch)),
            "{result:?}"
        );
        assert_eq!(kept, None);
    }
    Ok(())
}

#[test]
fn a_checksum_file_without_this_package_stops_before_the_download() -> TestResult {
    let data = payload();
    let digest = sha256_hex(&data);
    for checksum in [
        format!("{digest}  cresoedit-2.3.0-linux-aarch64.tar.gz\n"),
        format!("{}  {NAME}\n", digest.get(..60).unwrap_or_default()),
        String::new(),
    ] {
        let (result, kept) = run(Some(data.clone()), (200, checksum), data.len() as u64)?;
        assert!(matches!(result, Err(UpdateError::Release(_))), "{result:?}");
        assert_eq!(kept, None);
    }
    Ok(())
}

#[test]
fn a_missing_checksum_file_or_package_fails_without_leaving_a_file() -> TestResult {
    let data = payload();
    let (result, kept) = run(Some(data.clone()), (404, String::new()), data.len() as u64)?;
    assert!(matches!(result, Err(UpdateError::Http(_))), "{result:?}");
    assert_eq!(kept, None);

    let checksum = format!("{}  {NAME}\n", sha256_hex(&data));
    let (result, kept) = run(None, (200, checksum), data.len() as u64)?;
    assert!(matches!(result, Err(UpdateError::Http(_))), "{result:?}");
    assert_eq!(kept, None);
    Ok(())
}
