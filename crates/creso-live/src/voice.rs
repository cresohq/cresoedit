//! The voice of Live: `tts-server` of qwentts.cpp, run as a separate program.
//!
//! It is a program of its own because it brings its own copy of `ggml` next to Whisper's, and so
//! that a crash in it does not take the editor down. It starts when a call or a reply that is read
//! aloud needs it, listens on this computer only, and ends [`KEEP_LOADED`] after its last use to
//! free its memory.

mod client;
mod device;
mod extensions;
mod guard;
mod numbers;
mod pace;
mod passage;
mod pauses;
mod repetition;
mod speaker;
mod speech;
mod tempo;
#[cfg(test)]
pub(crate) mod test_server;

use std::io;
use std::net::{Ipv4Addr, TcpListener};
use std::path::{Path, PathBuf, absolute};
use std::process::{Child, Command, Stdio};
use std::ptr;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, Weak};
use std::thread;
use std::time::{Duration, Instant};

use creso_speech::VoiceModelFiles;
use thiserror::Error;
use tracing::{debug, info, warn};

pub(crate) use client::VoiceClient;
use device::{DEVICES, Remembered};
pub use guard::{VOICE_CLI_ARG, run_voice_guard_if_requested};
pub(crate) use passage::Passage;
pub(crate) use speaker::{Speaker, VoiceEvent};
pub(crate) use speech::Speech;
use tempo::SharedTempo;

/// How long the model stays in memory after its last use, like Whisper after dictation.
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
    /// The computer makes speech more slowly than it plays.
    #[error("this computer is too slow for the voice")]
    TooSlow,
    /// The program did not answer a request.
    #[error("the voice stopped working: {0}")]
    Request(#[from] Box<ureq::Error>),
}

/// The voice program that belongs to this installation, if it has one.
#[must_use]
pub fn voice_program() -> Option<PathBuf> {
    if let Some(named) = std::env::var_os(PROGRAM_ENV) {
        return Some(PathBuf::from(named)).filter(|path| path.is_file());
    }
    programs_of(&std::env::current_exe().ok()?).find(|path| path.is_file())
}

/// Where the voice of the app at `executable` can be: next to it, and for the console copy
/// `bin\cresoedit.exe` of the Windows package in the folder above.
fn programs_of(executable: &Path) -> impl Iterator<Item = PathBuf> {
    let folders = executable.ancestors().skip(1);
    let in_bin = executable
        .parent()
        .and_then(Path::file_name)
        .is_some_and(|name| name.eq_ignore_ascii_case("bin"));
    folders
        .take(if cfg!(windows) && in_bin { 2 } else { 1 })
        .map(|folder| folder.join(PROGRAM_NAME))
}

/// Who needs the voice now.
#[derive(Debug, Default)]
struct Uses {
    active: usize,
    /// Grows with every use, so an earlier timer does not stop a voice used again since.
    total: u64,
}

/// Starts the voice when it is needed and keeps it for a while after its last use.
#[derive(Debug, Default)]
pub struct VoiceEngine {
    running: Mutex<Option<Arc<RunningVoice>>>,
    uses: Mutex<Uses>,
    device: Mutex<Remembered>,
    pub(crate) tempo: SharedTempo,
}

impl VoiceEngine {
    fn uses(&self) -> MutexGuard<'_, Uses> {
        self.uses.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Keeps the voice loaded, once it is started, until the result is dropped and
    /// [`KEEP_LOADED`] went by.
    pub(crate) fn hold(self: &Arc<Self>) -> VoiceUse {
        let mut uses = self.uses();
        uses.active += 1;
        uses.total += 1;
        VoiceUse {
            engine: Arc::clone(self),
            voice: OnceLock::new(),
        }
    }

    /// The running voice, started first when needed. Blocks until the model is loaded.
    fn start(
        &self,
        program: &Path,
        files: &VoiceModelFiles,
    ) -> Result<Arc<RunningVoice>, VoiceError> {
        let mut running = self.running.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(voice) = running.as_ref()
            && voice.client.is_ready()
        {
            return Ok(Arc::clone(voice));
        }
        // Stops one that no longer answers before its replacement loads the model again.
        *running = None;
        let mut order = self.remembered().order(Instant::now());
        let first = order.next();
        // Asked only when the first device was not good.
        let others = order.filter(|device| device::worth_trying(*device, || device_list(program)));
        let order = first.into_iter().chain(others);
        let (device, voice) = device::choose(
            order,
            |device| measured_voice(program, files, device),
            |voice| {
                Ok(*voice
                    .client
                    .speed
                    .insert(device::measure_again(&voice.client)?))
            },
        )?;
        self.remembered().set(device, Instant::now());
        let voice = Arc::new(voice);
        *running = Some(Arc::clone(&voice));
        Ok(voice)
    }

    fn remembered(&self) -> MutexGuard<'_, Remembered> {
        self.device.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Ends `slow`, which got too slow. The next use measures again and may take another device.
    ///
    /// Leaves another voice alone: a newer use may have started one meanwhile.
    fn give_up(&self, slow: &Weak<RunningVoice>) {
        let voice = self
            .running
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take_if(|voice| ptr::eq(Arc::as_ptr(voice), slow.as_ptr()));
        if voice.is_some() {
            self.remembered().forget();
        }
        drop(voice);
    }

    /// Whether nobody needed the voice since its use number `total` ended.
    fn is_unused_since(&self, total: u64) -> bool {
        let uses = self.uses();
        uses.active == 0 && uses.total == total
    }

    /// Frees the model once nobody used it for [`KEEP_LOADED`].
    fn stop_later(self: &Arc<Self>, total: u64) {
        let engine = Arc::clone(self);
        let timer = thread::Builder::new()
            .name(String::from("creso-voice-idle"))
            .spawn(move || {
                thread::sleep(KEEP_LOADED);
                if engine.is_unused_since(total) {
                    debug!("Freeing the voice after a time without use");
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

/// Somebody who needs the voice, see [`VoiceEngine::hold`].
#[derive(Debug)]
pub(crate) struct VoiceUse {
    engine: Arc<VoiceEngine>,
    /// What [`Self::start`] got.
    voice: OnceLock<Weak<RunningVoice>>,
}

impl VoiceUse {
    /// Gets the voice ready. Blocks until the model is loaded.
    pub(crate) fn start(
        &self,
        program: &Path,
        files: &VoiceModelFiles,
    ) -> Result<VoiceClient, VoiceError> {
        let voice = self.engine.start(program, files)?;
        let _ = self.voice.set(Arc::downgrade(&voice));
        let mut client = voice.client.clone();
        client.tempo = self.engine.tempo.clone();
        Ok(client)
    }

    /// The voice got too slow: the next use starts another one.
    pub(crate) fn give_up(&self) {
        if let Some(voice) = self.voice.get() {
            self.engine.give_up(voice);
        }
    }
}

impl Drop for VoiceUse {
    fn drop(&mut self) {
        let mut uses = self.engine.uses();
        uses.active = uses.active.saturating_sub(1);
        let (active, total) = (uses.active, uses.total);
        drop(uses);
        if active == 0 {
            self.engine.stop_later(total);
        }
    }
}

/// Starts the voice on a device of [`DEVICES`] and says how fast it is.
fn measured_voice(
    program: &Path,
    files: &VoiceModelFiles,
    device: usize,
) -> Result<(RunningVoice, f64), VoiceError> {
    let name = DEVICES.get(device).copied().flatten();
    let mut voice = RunningVoice::start(program, files, name)?;
    // Without a choice there is nothing to compare.
    let speed = if DEVICES.len() > 1 {
        *voice.client.speed.insert(device::measure(&voice.client)?)
    } else {
        f64::INFINITY
    };
    Ok((voice, speed))
}

/// What the program says about its devices, unless it hangs.
fn device_list(program: &Path) -> Option<String> {
    guard::device_list(program)
        .inspect_err(|err| warn!(%err, "The voice could not list its devices"))
        .ok()
}

/// The program and the way to talk to it. Dropping it ends the program.
#[derive(Debug)]
pub(crate) struct RunningVoice {
    child: Child,
    pub(crate) client: VoiceClient,
}

impl RunningVoice {
    fn start(
        program: &Path,
        files: &VoiceModelFiles,
        device: Option<&str>,
    ) -> Result<Self, VoiceError> {
        let started = Instant::now();
        let port = free_port()?;
        // Proves later that the program answering on the port is this one.
        let name = creso_agents::creso_mcp::transport::generate_token()?;
        let mut command = Command::new(std::env::current_exe()?);
        command
            .arg(VOICE_CLI_ARG)
            // The voice runs in its own folder.
            .arg(absolute(program)?)
            .arg("--model")
            .arg(absolute(&files.talker)?)
            .arg("--codec")
            .arg(absolute(&files.codec)?)
            .args(["--host", "127.0.0.1", "--port", &port.to_string()])
            .args(["--alias", &name]);
        if let Some(device) = device {
            command.args(["--device", device]);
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
/// at once and is reported as not ready.
fn free_port() -> io::Result<u16> {
    Ok(TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?
        .local_addr()?
        .port())
}

#[cfg(test)]
mod tests {
    use std::io;
    use std::path::Path;
    use std::process::{Command, Stdio};
    use std::sync::{Arc, PoisonError};

    use super::{RunningVoice, VoiceClient, VoiceEngine, programs_of};

    /// A voice that ends when its input closes.
    fn voice() -> io::Result<Arc<RunningVoice>> {
        let program = if cfg!(windows) { "sort" } else { "cat" };
        Ok(Arc::new(RunningVoice {
            child: Command::new(program).stdin(Stdio::piped()).spawn()?,
            client: VoiceClient::new(1, String::new()),
        }))
    }

    #[test]
    fn a_slow_voice_does_not_take_a_newer_one_with_it() -> io::Result<()> {
        let engine = VoiceEngine::default();
        let (old, new) = (voice()?, voice()?);
        let running = || {
            let running = engine.running.lock();
            running.unwrap_or_else(PoisonError::into_inner).is_some()
        };
        *engine
            .running
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(Arc::clone(&new));
        engine.give_up(&Arc::downgrade(&old));
        assert!(running());
        engine.give_up(&Arc::downgrade(&new));
        assert!(!running());
        Ok(())
    }

    #[test]
    #[cfg(windows)]
    fn both_programs_of_the_windows_package_find_the_voice() {
        let package = Path::new(r"C:\Apps\CresoEdit\cresoedit-voice.exe");
        let found: Vec<_> = programs_of(&package.with_file_name("cresoedit.exe")).collect();
        assert_eq!(found, [package]);
        // Its own folder first: somebody may have unpacked the ZIP into a folder of that name.
        for bin in ["bin", "BIN"] {
            let folder = Path::new(r"C:\Apps\CresoEdit").join(bin);
            let program = folder.join("cresoedit.exe");
            let found: Vec<_> = programs_of(&program).collect();
            assert_eq!(found, [folder.join("cresoedit-voice.exe"), package.into()]);
        }
    }

    #[test]
    #[cfg(not(windows))]
    fn the_voice_is_next_to_the_program() {
        for folder in ["/usr/lib/cresoedit", "/opt/bin"] {
            let folder = Path::new(folder);
            let found: Vec<_> = programs_of(&folder.join("cresoedit")).collect();
            assert_eq!(found, [folder.join("cresoedit-voice")]);
        }
    }

    #[test]
    fn the_voice_stays_while_somebody_needs_it() {
        let engine = Arc::new(VoiceEngine::default());
        let reading = engine.hold();
        let call = engine.hold();
        // The reading ended while the call goes on: its end must not free the voice.
        drop(reading);
        assert!(!engine.is_unused_since(2));
        drop(call);
        assert!(engine.is_unused_since(2));
        // Used again since: only the end of the newest use counts.
        drop(engine.hold());
        assert!(!engine.is_unused_since(2));
        assert!(engine.is_unused_since(3));
    }
}
