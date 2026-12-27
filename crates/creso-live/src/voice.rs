//! The voice of Live: `tts-server` of qwentts.cpp, run as a separate program.
//!
//! It is a program of its own because it brings its own copy of `ggml` next to Whisper's, and so
//! that a crash in it does not take the editor down. It starts with the first call, listens on
//! this computer only, and ends [`KEEP_LOADED`] after the last call to free its memory.

mod client;
mod guard;
mod pauses;
mod speaker;
#[cfg(test)]
pub(crate) mod test_server;

use std::io;
use std::net::{Ipv4Addr, TcpListener};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use creso_speech::VoiceModelFiles;
use thiserror::Error;
use tracing::{debug, info, warn};

pub(crate) use client::VoiceClient;
pub use guard::{VOICE_CLI_ARG, run_voice_guard_if_requested};
pub(crate) use speaker::{Speaker, VoiceEvent};

/// How long the model stays in memory after the last call, like Whisper after dictation.
const KEEP_LOADED: Duration = Duration::from_mins(5);
/// Longest wait for the program to load the model.
const START_TIMEOUT: Duration = Duration::from_secs(60);
const START_POLL: Duration = Duration::from_millis(50);
/// How long the program may take to end by itself.
const STOP_TIMEOUT: Duration = Duration::from_secs(2);

/// Names another program to use as the voice, for development builds.
const PROGRAM_ENV: &str = "CRESO_VOICE_PROGRAM";
const PROGRAM_NAME: &str = if cfg!(windows) {
    "cresoedit-voice.exe"
} else {
    "cresoedit-voice"
};

/// Why the voice does not work.
#[derive(Debug, Error)]
pub enum VoiceError {
    /// The program could not be started.
    #[error("the voice could not be started: {0}")]
    Start(#[from] io::Error),
    /// The program ended or did not get ready.
    #[error("the voice did not get ready")]
    NotReady,
    /// The program did not answer a request.
    #[error("the voice stopped working: {0}")]
    Request(#[from] Box<ureq::Error>),
}

/// The voice program that belongs to this installation, if it has one.
#[must_use]
pub fn voice_program() -> Option<PathBuf> {
    let named = std::env::var_os(PROGRAM_ENV).map(PathBuf::from);
    let next_to_app = || Some(std::env::current_exe().ok()?.with_file_name(PROGRAM_NAME));
    named.or_else(next_to_app).filter(|path| path.is_file())
}

/// Starts the voice when it is needed and keeps it for a while after a call.
#[derive(Debug, Default)]
pub struct VoiceEngine {
    running: Mutex<Option<Arc<RunningVoice>>>,
    /// Grows with every use, so an earlier timer does not stop a voice used again since.
    uses: AtomicU64,
}

impl VoiceEngine {
    /// The running voice, started first when needed. Blocks until the model is loaded.
    pub(crate) fn start(
        &self,
        program: &Path,
        files: &VoiceModelFiles,
    ) -> Result<Arc<RunningVoice>, VoiceError> {
        self.uses.fetch_add(1, Ordering::Relaxed);
        let mut running = self.running.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(voice) = running.as_ref()
            && voice.client.is_ready()
        {
            return Ok(Arc::clone(voice));
        }
        // Stops one that no longer answers before its replacement loads the model again.
        *running = None;
        let voice = Arc::new(RunningVoice::start(program, files)?);
        *running = Some(Arc::clone(&voice));
        Ok(voice)
    }

    /// Frees the model once nobody used it for [`KEEP_LOADED`].
    pub(crate) fn release_later(self: &Arc<Self>) {
        let uses = self.uses.fetch_add(1, Ordering::Relaxed) + 1;
        let engine = Arc::clone(self);
        let timer = thread::Builder::new()
            .name(String::from("creso-voice-idle"))
            .spawn(move || {
                thread::sleep(KEEP_LOADED);
                if engine.uses.load(Ordering::Relaxed) == uses {
                    debug!("Freeing the voice after a time without calls");
                    engine.stop();
                }
            });
        if let Err(err) = timer {
            warn!(%err, "Could not start the voice's idle timer");
            self.stop();
        }
    }

    /// Ends the voice now.
    pub fn stop(&self) {
        let voice = self
            .running
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        drop(voice);
    }
}

/// The program and the way to talk to it. Dropping it ends the program.
#[derive(Debug)]
pub(crate) struct RunningVoice {
    child: Child,
    pub(crate) client: VoiceClient,
}

impl RunningVoice {
    fn start(program: &Path, files: &VoiceModelFiles) -> Result<Self, VoiceError> {
        let started = Instant::now();
        let port = free_port()?;
        // Proves later that the program answering on the port is this one.
        let name = creso_agents::creso_mcp::transport::generate_token()?;
        let mut command = Command::new(std::env::current_exe()?);
        command
            .arg(VOICE_CLI_ARG)
            .arg(program)
            .arg("--model")
            .arg(&files.talker)
            .arg("--codec")
            .arg(&files.codec)
            .args(["--host", "127.0.0.1", "--port", &port.to_string()])
            .args(["--alias", &name]);
        if cfg!(target_os = "macos") {
            command.args(["--device", "MTL0"]);
        }
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        creso_core::child_env::hide_console(&mut command);
        let mut voice = Self {
            child: command.spawn()?,
            client: VoiceClient::new(port, name),
        };
        while !voice.client.is_ready() {
            if voice.child.try_wait()?.is_some() || started.elapsed() > START_TIMEOUT {
                return Err(VoiceError::NotReady);
            }
            thread::sleep(START_POLL);
        }
        info!(took = ?started.elapsed(), "Loaded the voice");
        Ok(voice)
    }
}

impl Drop for RunningVoice {
    fn drop(&mut self) {
        // The guard ends the program and itself once its input closes.
        drop(self.child.stdin.take());
        let started = Instant::now();
        while started.elapsed() < STOP_TIMEOUT {
            if !matches!(self.child.try_wait(), Ok(None)) {
                return;
            }
            thread::sleep(START_POLL);
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// A port nobody listens on now. Another program could still take it first; the voice then ends
/// at once and the call says that it did not get ready.
fn free_port() -> io::Result<u16> {
    Ok(TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?
        .local_addr()?
        .port())
}
