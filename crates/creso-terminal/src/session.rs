//! Live native PTY terminal session backed by `portable-pty` and a background reader thread.

use std::ffi::OsStr;
use std::fmt;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::thread;
use std::time::Duration;

use portable_pty::{Child, ChildKiller, CommandBuilder, MasterPty, PtySize, native_pty_system};
use tracing::{debug, warn};

use crate::command::{CommandSpec, TerminalExit, is_login_shell, shell_command_args};
use crate::emulator::{MIN_COLS, MIN_ROWS, TerminalEmulator};
use crate::error::TerminalError;
use crate::paste::encode_paste;
use crate::remote::{self, RemoteRun};
use crate::search::TerminalText;
use crate::snapshot::TerminalSnapshot;

mod replies;
use replies::{ReplyDispatcher, WeakWriter};

/// Default number of scrollback lines retained by a live terminal session.
const DEFAULT_SCROLLBACK_LEN: usize = 5_000;
/// Chunk size for background PTY reads.
const READ_BUFFER_SIZE: usize = 4_096;
/// How often the exit watcher polls a running command for its exit status.
const EXIT_POLL_INTERVAL: Duration = Duration::from_millis(50);
/// After the command exits, how long to wait for the reader to drain the remaining output.
const OUTPUT_DRAIN_STEP: Duration = Duration::from_millis(20);
const OUTPUT_DRAIN_STEPS: u32 = 25;

type SharedChild = Arc<Mutex<Option<Box<dyn Child + Send + Sync>>>>;
/// The PTY master writer, owned by [`TerminalSession`] and referenced weakly by the lazy
/// query-reply thread so dropping the session still drops the underlying writer immediately.
type SharedWriter = Arc<Mutex<Box<dyn Write + Send>>>;

/// Live native PTY terminal session with background output parsing and lock-free revision polling.
///
/// All PTY output reading happens on a dedicated background OS thread so callers (including UI
/// threads) never block waiting for shell output.
pub struct TerminalSession {
    emulator: Arc<Mutex<TerminalEmulator>>,
    master: Mutex<Box<dyn MasterPty + Send>>,
    writer: SharedWriter,
    /// Taken in [`Drop`] so the shell can be stopped and reaped off the caller's thread.
    child: SharedChild,
    killer: Mutex<Box<dyn ChildKiller + Send + Sync>>,
    /// Set once by the reader thread when a command session's process has ended.
    exit: Arc<OnceLock<TerminalExit>>,
    /// `true` after [`Self::interrupt`] sent `Ctrl+C`; the next stop request escalates.
    interrupted: AtomicBool,
    alive: Arc<AtomicBool>,
    revision: Arc<AtomicU64>,
    cwd: Option<PathBuf>,
}

impl fmt::Debug for TerminalSession {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TerminalSession")
            .field("alive", &self.is_alive())
            .field("revision", &self.revision())
            .field("cwd", &self.cwd)
            .finish_non_exhaustive()
    }
}

impl TerminalSession {
    /// Spawns a new interactive shell inside a native PTY.
    ///
    /// `rows` and `cols` are clamped to at least `2x10`. If `cwd` is `Some(dir)` and `dir`
    /// exists as a directory, the shell starts in that directory.
    ///
    /// # Errors
    ///
    /// Returns [`TerminalError::PtyOpen`] if the OS PTY cannot be opened or cloned, or
    /// [`TerminalError::SpawnShell`] if the shell process or reader thread fails to start.
    pub fn spawn(cwd: Option<&Path>, rows: u16, cols: u16) -> Result<Self, TerminalError> {
        Self::spawn_with_env(cwd, rows, cols, &[])
    }

    /// Like [`Self::spawn`], with extra environment variables for the shell (for example the
    /// project's active environment). They override inherited variables of the same name.
    ///
    /// # Errors
    ///
    /// Same as [`Self::spawn`].
    pub fn spawn_with_env(
        cwd: Option<&Path>,
        rows: u16,
        cols: u16,
        env: &[(String, String)],
    ) -> Result<Self, TerminalError> {
        if let Some(cmd) = remote::command_for(cwd, RemoteRun::Shell, env)? {
            return Self::spawn_remote(cmd, cwd, rows, cols, false);
        }
        let shell = resolve_shell();
        let mut cmd = CommandBuilder::new(&shell);
        if cfg!(unix) && is_login_shell(&shell) {
            cmd.arg("-l");
        }
        for (key, value) in env {
            cmd.env(key, value);
        }
        Self::spawn_with(cmd, cwd, rows, cols, false)
    }

    /// Runs one command line through the user's shell inside a native PTY.
    ///
    /// The session ends when the command exits; [`Self::exit_status`] then reports how it
    /// ended and a dimmed `[Task exited with code N]` line is appended to the output.
    ///
    /// # Errors
    ///
    /// Same as [`Self::spawn`].
    pub fn spawn_command(
        cwd: Option<&Path>,
        rows: u16,
        cols: u16,
        spec: &CommandSpec,
    ) -> Result<Self, TerminalError> {
        if let Some(cmd) = remote::command_for(cwd, RemoteRun::Command(&spec.command), &spec.env)? {
            return Self::spawn_remote(cmd, cwd, rows, cols, true);
        }
        let shell = resolve_shell();
        let mut cmd = CommandBuilder::new(&shell);
        cmd.args(shell_command_args(&shell, &spec.command));
        for (key, value) in &spec.env {
            cmd.env(key, value);
        }
        Self::spawn_with(cmd, cwd, rows, cols, true)
    }

    /// Runs `program` with `args` directly (not through the user's shell) inside a native PTY.
    ///
    /// Meant for helper programs such as a `tail` that follows a file. Unlike
    /// [`Self::spawn_command`], no exit line is appended: the session simply ends when the
    /// program closes the terminal. `program` is looked up on `PATH`.
    ///
    /// # Errors
    ///
    /// Same as [`Self::spawn`].
    pub fn spawn_program<S: AsRef<OsStr>>(
        program: &str,
        args: &[S],
        rows: u16,
        cols: u16,
    ) -> Result<Self, TerminalError> {
        let mut cmd = CommandBuilder::new(program);
        cmd.args(args);
        Self::spawn_with(cmd, None, rows, cols, false)
    }

    /// Starts an `ssh` terminal for a remote folder and remembers that folder as its cwd.
    fn spawn_remote(
        cmd: CommandBuilder,
        cwd: Option<&Path>,
        rows: u16,
        cols: u16,
        report_exit: bool,
    ) -> Result<Self, TerminalError> {
        let mut session = Self::spawn_with(cmd, None, rows, cols, report_exit)?;
        session.cwd = cwd.map(Path::to_path_buf);
        Ok(session)
    }

    fn spawn_with(
        mut cmd: CommandBuilder,
        cwd: Option<&Path>,
        rows: u16,
        cols: u16,
        report_exit: bool,
    ) -> Result<Self, TerminalError> {
        let rows = rows.max(MIN_ROWS);
        let cols = cols.max(MIN_COLS);

        let pty_system = native_pty_system();
        let pair = pty_system
            .openpty(PtySize {
                rows,
                cols,
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|err| TerminalError::PtyOpen(err.to_string()))?;

        configure_pty_command(&mut cmd);

        let effective_cwd = cwd.filter(|dir| dir.is_dir()).map(Path::to_path_buf);
        // A task must not silently run somewhere else when its directory is missing.
        if report_exit
            && let Some(dir) = cwd
            && effective_cwd.is_none()
        {
            return Err(TerminalError::SpawnShell(format!(
                "working directory not found: {}",
                dir.display()
            )));
        }
        if let Some(dir) = &effective_cwd {
            cmd.cwd(dir);
        }

        let child = pair
            .slave
            .spawn_command(cmd)
            .map_err(|err| TerminalError::SpawnShell(err.to_string()))?;

        let killer = child.clone_killer();
        // Drop the slave handle immediately so the master receives EOF when the shell exits.
        drop(pair.slave);

        let reader = pair
            .master
            .try_clone_reader()
            .map_err(|err| TerminalError::PtyOpen(err.to_string()))?;
        let writer: SharedWriter = Arc::new(Mutex::new(
            pair.master
                .take_writer()
                .map_err(|err| TerminalError::PtyOpen(err.to_string()))?,
        ));

        let emulator = Arc::new(Mutex::new(TerminalEmulator::new(
            rows,
            cols,
            DEFAULT_SCROLLBACK_LEN,
        )));
        let alive = Arc::new(AtomicBool::new(true));
        let revision = Arc::new(AtomicU64::new(1));
        let child: SharedChild = Arc::new(Mutex::new(Some(child)));
        let exit = Arc::new(OnceLock::new());

        let reader_done = Arc::new(AtomicBool::new(false));
        spawn_reader_thread(ReaderState {
            reader,
            writer: Arc::downgrade(&writer),
            emulator: Arc::clone(&emulator),
            alive: Arc::clone(&alive),
            revision: Arc::clone(&revision),
            done: report_exit.then(|| Arc::clone(&reader_done)),
        })?;
        if report_exit {
            spawn_exit_watcher(ExitWatch {
                child: Arc::clone(&child),
                exit: Arc::clone(&exit),
                emulator: Arc::clone(&emulator),
                alive: Arc::clone(&alive),
                revision: Arc::clone(&revision),
                reader_done,
            })?;
        }

        Ok(Self {
            emulator,
            master: Mutex::new(pair.master),
            writer,
            child,
            killer: Mutex::new(killer),
            exit,
            interrupted: AtomicBool::new(false),
            alive,
            revision,
            cwd: effective_cwd,
        })
    }

    /// Writes raw input bytes (e.g. keystrokes or escape sequences) to the PTY and flushes.
    ///
    /// # Errors
    ///
    /// Returns [`TerminalError::Write`] if writing to or flushing the PTY fails.
    pub fn write_bytes(&self, bytes: &[u8]) -> Result<(), TerminalError> {
        let mut writer = lock_unpoisoned(&self.writer);
        writer.write_all(bytes)?;
        writer.flush()?;
        Ok(())
    }

    /// Writes a UTF-8 string to the PTY and flushes.
    ///
    /// # Errors
    ///
    /// Returns [`TerminalError::Write`] if writing to or flushing the PTY fails.
    pub fn write_str(&self, text: &str) -> Result<(), TerminalError> {
        self.write_bytes(text.as_bytes())
    }

    /// Pastes `text` like other terminals do (see [`encode_paste`]).
    ///
    /// When the program has bracketed paste mode on, the text is wrapped in paste markers so a
    /// shell puts it on the command line instead of running it; line breaks become carriage
    /// returns either way. Empty text sends nothing.
    ///
    /// # Errors
    ///
    /// Returns [`TerminalError::Write`] if writing to or flushing the PTY fails.
    pub fn paste(&self, text: &str) -> Result<(), TerminalError> {
        let bracketed = lock_unpoisoned(&self.emulator).bracketed_paste();
        let bytes = encode_paste(text, bracketed);
        if bytes.is_empty() {
            return Ok(());
        }
        self.write_bytes(&bytes)
    }

    /// Resizes both the underlying PTY and the VT100 emulator grid (clamped to at least `2x10`).
    ///
    /// # Errors
    ///
    /// Returns [`TerminalError::Resize`] if the OS PTY resize ioctl fails.
    pub fn resize(&self, rows: u16, cols: u16) -> Result<(), TerminalError> {
        let rows = rows.max(MIN_ROWS);
        let cols = cols.max(MIN_COLS);

        lock_unpoisoned(&self.master)
            .resize(PtySize {
                rows,
                cols,
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|err| TerminalError::Resize(err.to_string()))?;

        lock_unpoisoned(&self.emulator).resize(rows, cols);
        self.revision.fetch_add(1, Ordering::Release);
        Ok(())
    }

    /// Adjusts the scrollback viewport offset by `delta_lines`.
    ///
    /// Positive values scroll up into older scrollback history; negative values scroll down
    /// toward the live bottom (`0`).
    pub fn scroll_by(&self, delta_lines: isize) {
        let mut emulator = lock_unpoisoned(&self.emulator);
        let current = emulator.scrollback();
        let next = if delta_lines >= 0 {
            current.saturating_add(delta_lines.unsigned_abs())
        } else {
            current.saturating_sub(delta_lines.unsigned_abs())
        };
        emulator.set_scrollback(next);
        if emulator.scrollback() != current {
            self.revision.fetch_add(1, Ordering::Release);
        }
    }

    /// Scrolls the viewport back to the live bottom (`scrollback_offset == 0`).
    pub fn scroll_to_bottom(&self) {
        let mut emulator = lock_unpoisoned(&self.emulator);
        if emulator.scrollback() != 0 {
            emulator.set_scrollback(0);
            self.revision.fetch_add(1, Ordering::Release);
        }
    }

    /// Scrolls the viewport to `offset` lines above the live bottom (clamped to the history).
    pub fn scroll_to(&self, offset: usize) {
        let mut emulator = lock_unpoisoned(&self.emulator);
        let current = emulator.scrollback();
        emulator.set_scrollback(offset);
        if emulator.scrollback() != current {
            self.revision.fetch_add(1, Ordering::Release);
        }
    }

    /// Captures the plain text of the scrollback and the viewport for Find.
    ///
    /// Locks the emulator while reading every row, so call it off the UI thread.
    pub fn text(&self) -> TerminalText {
        let revision = self.revision();
        lock_unpoisoned(&self.emulator).text(revision)
    }

    /// Clears the displayed output and the scrollback of this session on our side only.
    ///
    /// Nothing is written to the PTY: the running program and the shell's typed input are left
    /// alone, and the line the cursor is on stays at the top (see
    /// [`TerminalEmulator::clear_screen`]).
    pub fn clear(&self) {
        lock_unpoisoned(&self.emulator).clear_screen();
        self.revision.fetch_add(1, Ordering::Release);
    }

    /// Returns the current revision counter using a lock-free atomic load for cheap UI polling.
    pub fn revision(&self) -> u64 {
        self.revision.load(Ordering::Acquire)
    }

    /// Returns `true` while the background PTY reader has not observed EOF or exit.
    pub fn is_alive(&self) -> bool {
        self.alive.load(Ordering::Acquire)
    }

    /// Captures a point-in-time [`TerminalSnapshot`] of the terminal grid and session metadata.
    /// Locks the emulator while copying the viewport.
    pub fn snapshot(&self) -> TerminalSnapshot {
        let is_alive = self.is_alive();
        let revision = self.revision();
        lock_unpoisoned(&self.emulator).snapshot(is_alive, revision)
    }

    /// How a command session ended (`None` while running, for shells, or if unknown).
    pub fn exit_status(&self) -> Option<&TerminalExit> {
        self.exit.get()
    }

    /// Asks the running program to stop.
    ///
    /// The first call sends `Ctrl+C` (`SIGINT` to the foreground process group, like pressing
    /// it in the terminal); later calls send `SIGHUP` to the shell process. Does nothing once
    /// the session has ended.
    pub fn interrupt(&self) {
        if !self.is_alive() {
            return;
        }
        if self.interrupted.swap(true, Ordering::AcqRel) {
            let killed = lock_unpoisoned(&self.killer).kill();
            if let Err(err) = killed {
                debug!(error = %err, "PTY child already exited before stop");
            }
        } else if let Err(err) = self.write_bytes(b"\x03") {
            debug!(error = %err, "ignoring Ctrl+C write failure during stop");
        }
    }

    /// Stops the command right away: `Ctrl+C` for its process group and `SIGHUP` for the shell.
    pub fn terminate(&self) {
        if !self.is_alive() {
            return;
        }
        if let Err(err) = self.write_bytes(b"\x03") {
            debug!(error = %err, "ignoring Ctrl+C write failure during terminate");
        }
        self.interrupted.store(true, Ordering::Release);
        let killed = lock_unpoisoned(&self.killer).kill();
        if let Err(err) = killed {
            debug!(error = %err, "PTY child already exited before terminate");
        }
    }

    /// Asks the program to end (`SIGHUP`) without typing `Ctrl+C` into its terminal.
    pub fn hang_up(&self) {
        if !self.is_alive() {
            return;
        }
        let killed = lock_unpoisoned(&self.killer).kill();
        if let Err(err) = killed {
            debug!(error = %err, "PTY child already exited before hang-up");
        }
    }

    /// Shows `bytes` in the terminal as if the program had printed them (for status lines).
    pub fn append_output(&self, bytes: &[u8]) {
        lock_unpoisoned(&self.emulator).process(bytes);
        self.revision.fetch_add(1, Ordering::Release);
    }

    /// Returns the initial working directory of the session, if one was configured and existed.
    pub fn cwd(&self) -> Option<&Path> {
        self.cwd.as_deref()
    }
}

impl Drop for TerminalSession {
    fn drop(&mut self) {
        self.alive.store(false, Ordering::Release);
        let child = lock_unpoisoned(&self.child).take();
        if let Some(child) = child {
            reap_child_in_background(child);
        }
    }
}

/// Stops and reaps the shell on a short-lived thread.
///
/// `portable-pty` sends `SIGHUP` and then sleeps in 50 ms steps before escalating to `SIGKILL`,
/// so killing inline would stall whichever thread drops the last session handle (usually the UI
/// thread when a terminal tab closes). Waiting afterwards also prevents zombie shell processes.
fn reap_child_in_background(child: Box<dyn Child + Send + Sync>) {
    let spawned = thread::Builder::new()
        .name("creso-pty-reaper".to_owned())
        .spawn(move || stop_and_reap(child));
    if let Err(err) = spawned {
        warn!(error = %err, "could not spawn PTY reaper thread; shell may linger until exit");
    }
}

fn stop_and_reap(mut child: Box<dyn Child + Send + Sync>) {
    if let Err(err) = child.kill() {
        debug!(error = %err, "shell child already exited before drop kill");
    }
    if let Err(err) = child.wait() {
        debug!(error = %err, "failed to reap shell child after kill");
    }
}

/// Acquires a mutex without panicking if a prior holder panicked.
fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Strips `AppImage` runtime variables and sets terminal capability hints on `cmd`.
fn configure_pty_command(cmd: &mut CommandBuilder) {
    creso_core::child_env::sanitize_with(|var| cmd.env_remove(var));
    cmd.env("TERM", "xterm-256color");
    cmd.env("COLORTERM", "truecolor");
}

/// Resolves the user's preferred shell from `$SHELL`, falling back to platform defaults.
fn resolve_shell() -> String {
    if let Ok(shell) = std::env::var("SHELL")
        && !shell.trim().is_empty()
    {
        return shell;
    }

    #[cfg(target_os = "macos")]
    {
        "/bin/zsh".to_owned()
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        "/bin/sh".to_owned()
    }
    #[cfg(windows)]
    {
        std::env::var("COMSPEC").unwrap_or_else(|_| "cmd.exe".to_owned())
    }
}

/// Everything the background reader thread owns.
struct ReaderState {
    reader: Box<dyn Read + Send>,
    /// Receives the replies to terminal queries in the program's output via a lazy worker thread.
    writer: WeakWriter,
    emulator: Arc<Mutex<TerminalEmulator>>,
    alive: Arc<AtomicBool>,
    revision: Arc<AtomicU64>,
    /// Set for command sessions: EOF is only reported here, the exit watcher owns `alive`.
    done: Option<Arc<AtomicBool>>,
}

/// Spawns the dedicated OS thread that streams PTY output into the [`TerminalEmulator`].
fn spawn_reader_thread(state: ReaderState) -> Result<(), TerminalError> {
    let ReaderState {
        mut reader,
        writer,
        emulator,
        alive,
        revision,
        done,
    } = state;
    thread::Builder::new()
        .name("creso-pty-reader".to_owned())
        .spawn(move || {
            let mut buf = [0_u8; READ_BUFFER_SIZE];
            let mut reply_dispatcher = ReplyDispatcher::new(writer);
            loop {
                match reader.read(&mut buf) {
                    Ok(0) => {
                        debug!("PTY reader reached EOF");
                        break;
                    }
                    Ok(bytes_read) => {
                        if let Some(chunk) = buf.get(..bytes_read) {
                            let replies = lock_unpoisoned(&emulator).process_pty_output(chunk);
                            revision.fetch_add(1, Ordering::Release);
                            // The emulator lock is released here: never hold it while writing,
                            // and never block the reader thread on PTY input backpressure.
                            if !replies.is_empty() {
                                reply_dispatcher.send(replies);
                            }
                        }
                    }
                    Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
                    Err(err) => {
                        warn!(error = %err, "PTY reader stopped on I/O error");
                        break;
                    }
                }
            }
            if let Some(done) = done {
                done.store(true, Ordering::Release);
            } else {
                alive.store(false, Ordering::Release);
                revision.fetch_add(1, Ordering::Release);
            }
        })
        .map_err(|err| TerminalError::SpawnShell(err.to_string()))?;
    Ok(())
}

/// Everything the exit watcher of a command session owns.
struct ExitWatch {
    child: SharedChild,
    exit: Arc<OnceLock<TerminalExit>>,
    emulator: Arc<Mutex<TerminalEmulator>>,
    alive: Arc<AtomicBool>,
    revision: Arc<AtomicU64>,
    reader_done: Arc<AtomicBool>,
}

/// Watches a command's process (not the PTY) so the session ends when the process exits, even
/// if a background descendant keeps the terminal open, and stays running while the process
/// lives even if it closed its terminal handles.
fn spawn_exit_watcher(watch: ExitWatch) -> Result<(), TerminalError> {
    thread::Builder::new()
        .name("creso-pty-exit".to_owned())
        .spawn(move || {
            let status = match wait_for_exit(&watch.child) {
                ChildOutcome::Dropped => return,
                ChildOutcome::Unknown => None,
                ChildOutcome::Exited(status) => Some(status),
            };
            for _ in 0..OUTPUT_DRAIN_STEPS {
                if watch.reader_done.load(Ordering::Acquire) {
                    break;
                }
                thread::sleep(OUTPUT_DRAIN_STEP);
            }
            if let Some(status) = status {
                lock_unpoisoned(&watch.emulator).process(status.footer().as_bytes());
                let _ = watch.exit.set(status);
            }
            watch.alive.store(false, Ordering::Release);
            watch.revision.fetch_add(1, Ordering::Release);
        })
        .map_err(|err| TerminalError::SpawnShell(err.to_string()))?;
    Ok(())
}

/// How waiting for a command's process ended.
enum ChildOutcome {
    /// The process exited with this status.
    Exited(TerminalExit),
    /// The process is gone but its status could not be read.
    Unknown,
    /// The session was dropped (it took the child and stops it itself).
    Dropped,
}

/// Polls the child until it exits without holding the lock between attempts, so dropping the
/// session (which takes the child) never waits on this thread.
fn wait_for_exit(child: &SharedChild) -> ChildOutcome {
    loop {
        {
            let mut guard = lock_unpoisoned(child);
            let Some(running) = guard.as_mut() else {
                return ChildOutcome::Dropped;
            };
            match running.try_wait() {
                Ok(Some(status)) => return ChildOutcome::Exited(TerminalExit::from(&status)),
                Ok(None) => {}
                Err(err) => {
                    debug!(error = %err, "could not query PTY child exit status");
                    return ChildOutcome::Unknown;
                }
            }
        }
        thread::sleep(EXIT_POLL_INTERVAL);
    }
}

#[cfg(test)]
mod tests;
