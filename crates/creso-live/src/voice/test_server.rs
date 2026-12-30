//! A stand-in for the voice program: answers with a tone of a fixed length.

use std::io::{self, BufRead as _, BufReader, Read as _, Write as _};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

pub(crate) struct VoiceServer {
    pub(crate) port: u16,
    requests: Arc<Mutex<Vec<String>>>,
}

/// Bytes sent at once: 100 ms of sound.
const PIECE: usize = 4800;

impl VoiceServer {
    /// Serves until the test process ends.
    pub(crate) fn start(name: &'static str, sound_bytes: usize) -> io::Result<Self> {
        Self::start_slow(name, sound_bytes, Duration::ZERO)
    }

    /// The same, but needs `work` for every 100 ms of sound.
    pub(crate) fn start_slow(
        name: &'static str,
        sound_bytes: usize,
        work: Duration,
    ) -> io::Result<Self> {
        Self::serve(name, sound_bytes, work, None)
    }

    /// Returns this recording for the first sentence and 100 ms of tone afterwards.
    pub(crate) fn recorded(pcm: Vec<u8>) -> io::Result<Self> {
        Self::serve("me", PIECE, Duration::ZERO, Some(pcm.into()))
    }

    fn serve(
        name: &'static str,
        sound_bytes: usize,
        work: Duration,
        first: Option<Arc<[u8]>>,
    ) -> io::Result<Self> {
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        let port = listener.local_addr()?.port();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&requests);
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let seen = Arc::clone(&seen);
                let first = first.clone();
                thread::spawn(move || {
                    let _ = answer(stream, name, sound_bytes, work, &seen, first.as_deref());
                });
            }
        });
        Ok(Self { port, requests })
    }

    /// Bodies of the requests to speak.
    pub(crate) fn requests(&self) -> Vec<String> {
        self.requests
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

fn answer(
    stream: TcpStream,
    name: &str,
    sound_bytes: usize,
    work: Duration,
    seen: &Mutex<Vec<String>>,
    recording: Option<&[u8]>,
) -> io::Result<()> {
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut first = String::new();
    reader.read_line(&mut first)?;
    let mut length = 0;
    loop {
        let mut line = String::new();
        reader.read_line(&mut line)?;
        let line = line.trim().to_ascii_lowercase();
        if line.is_empty() {
            break;
        }
        if let Some(value) = line.strip_prefix("content-length:") {
            length = value.trim().parse().unwrap_or(0);
        }
    }
    let mut body = vec![0_u8; length];
    reader.read_exact(&mut body)?;
    let answer = if first.starts_with("POST") {
        let mut requests = seen.lock().unwrap_or_else(PoisonError::into_inner);
        requests.push(String::from_utf8_lossy(&body).into_owned());
        let first = requests.len() == 1;
        drop(requests);
        recording.filter(|_| first).map_or_else(
            || 3000_i16.to_le_bytes().repeat(sound_bytes / 2),
            <[u8]>::to_vec,
        )
    } else {
        format!(r#"{{"data":[{{"id":"{name}"}}]}}"#).into_bytes()
    };
    let mut stream = stream;
    write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        answer.len()
    )?;
    for piece in answer.chunks(PIECE) {
        thread::sleep(work);
        stream.write_all(piece)?;
    }
    Ok(())
}
