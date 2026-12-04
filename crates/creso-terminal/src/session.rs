//! Live native PTY terminal session backed by `portable-pty` and a background reader thread.

use std::fmt;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;

use portable_pty::{Child, CommandBuilder, MasterPty, PtySize, native_pty_system};
use tracing::{debug, warn};

use crate::emulator::{MIN_COLS, MIN_ROWS, TerminalEmulator};
use crate::error::TerminalError;
use crate::snapshot::TerminalSnapshot;

/// Default number of scrollback lines retained by a live terminal session.
const DEFAULT_SCROLLBACK_LEN: usize = 5_000;
/// Chunk size for background PTY reads.
const READ_BUFFER_SIZE: usize = 4_096;

/// Live native PTY terminal session with background output parsing and lock-free revision polling.
///
/// All PTY output reading happens on a dedicated background OS thread so callers (including UI
/// threads) never block waiting for shell output.
pub struct TerminalSession {
    emulator: Arc<Mutex<TerminalEmulator>>,
    master: Mutex<Box<dyn MasterPty + Send>>,
    writer: Mutex<Box<dyn Write + Send>>,
    /// Taken in [`Drop`] so the shell can be stopped and reaped off the caller's thread.
    child: Option<Box<dyn Child + Send + Sync>>,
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

        let shell = resolve_shell();
        let mut cmd = CommandBuilder::new(&shell);
        configure_shell_args(&mut cmd, &shell);
        cmd.env("TERM", "xterm-256color");
        cmd.env("COLORTERM", "truecolor");

        let effective_cwd = cwd.filter(|dir| dir.is_dir()).map(Path::to_path_buf);
        if let Some(dir) = &effective_cwd {
            cmd.cwd(dir);
        }

        let child = pair
            .slave
            .spawn_command(cmd)
            .map_err(|err| TerminalError::SpawnShell(err.to_string()))?;

        // Drop the slave handle immediately so the master receives EOF when the shell exits.
        drop(pair.slave);

        let reader = pair
            .master
            .try_clone_reader()
            .map_err(|err| TerminalError::PtyOpen(err.to_string()))?;
        let writer = pair
            .master
            .take_writer()
            .map_err(|err| TerminalError::PtyOpen(err.to_string()))?;

        let emulator = Arc::new(Mutex::new(TerminalEmulator::new(
            rows,
            cols,
            DEFAULT_SCROLLBACK_LEN,
        )));
        let alive = Arc::new(AtomicBool::new(true));
        let revision = Arc::new(AtomicU64::new(1));

        spawn_reader_thread(
            reader,
            Arc::clone(&emulator),
            Arc::clone(&alive),
            Arc::clone(&revision),
        )?;

        Ok(Self {
            emulator,
            master: Mutex::new(pair.master),
            writer: Mutex::new(writer),
            child: Some(child),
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

    /// Clears the terminal screen and sends `Ctrl+L` (`0x0c`) to prompt the shell to redraw.
    pub fn clear(&self) {
        lock_unpoisoned(&self.emulator).clear_screen();
        self.revision.fetch_add(1, Ordering::Release);
        if let Err(err) = self.write_bytes(b"\x0c") {
            debug!(error = %err, "ignoring Ctrl+L write failure during terminal clear");
        }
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

    /// Returns the initial working directory of the session, if one was configured and existed.
    pub fn cwd(&self) -> Option<&Path> {
        self.cwd.as_deref()
    }
}

impl Drop for TerminalSession {
    fn drop(&mut self) {
        self.alive.store(false, Ordering::Release);
        if let Some(child) = self.child.take() {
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

/// Adds interactive login flags for common Unix shells so the user's PATH and profile load.
#[cfg(unix)]
fn configure_shell_args(cmd: &mut CommandBuilder, shell: &str) {
    let basename = Path::new(shell)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    if matches!(basename, "zsh" | "bash" | "fish") {
        cmd.arg("-l");
    }
}

#[cfg(not(unix))]
fn configure_shell_args(_cmd: &mut CommandBuilder, _shell: &str) {}

/// Spawns the dedicated OS thread that streams PTY output into the [`TerminalEmulator`].
fn spawn_reader_thread(
    mut reader: Box<dyn Read + Send>,
    emulator: Arc<Mutex<TerminalEmulator>>,
    alive: Arc<AtomicBool>,
    revision: Arc<AtomicU64>,
) -> Result<(), TerminalError> {
    thread::Builder::new()
        .name("creso-pty-reader".to_owned())
        .spawn(move || {
            let mut buf = [0_u8; READ_BUFFER_SIZE];
            loop {
                match reader.read(&mut buf) {
                    Ok(0) => {
                        debug!("PTY reader reached EOF");
                        break;
                    }
                    Ok(bytes_read) => {
                        if let Some(chunk) = buf.get(..bytes_read) {
                            lock_unpoisoned(&emulator).process(chunk);
                            revision.fetch_add(1, Ordering::Release);
                        }
                    }
                    Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
                    Err(err) => {
                        warn!(error = %err, "PTY reader stopped on I/O error");
                        break;
                    }
                }
            }
            alive.store(false, Ordering::Release);
            revision.fetch_add(1, Ordering::Release);
        })
        .map_err(|err| TerminalError::SpawnShell(err.to_string()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;

    #[test]
    fn resolve_shell_returns_non_empty_path() {
        assert_ne!(resolve_shell().trim(), "");
    }

    #[test]
    fn live_pty_session_smoke_test() -> Result<(), Box<dyn std::error::Error>> {
        let temp_dir = std::env::temp_dir();
        let session = match TerminalSession::spawn(Some(&temp_dir), 24, 80) {
            Ok(session) => session,
            Err(TerminalError::PtyOpen(reason) | TerminalError::SpawnShell(reason)) => {
                // Restricted CI sandboxes may disallow PTY device creation; skip gracefully.
                debug!(%reason, "skipping live PTY smoke test in restricted sandbox");
                return Ok(());
            }
            Err(err) => return Err(Box::new(err)),
        };

        assert!(session.revision() >= 1);
        assert_eq!(session.cwd(), Some(temp_dir.as_path()));
        assert!(format!("{session:?}").contains("TerminalSession"));

        session.resize(28, 90)?;
        let resized = session.snapshot();
        assert_eq!(resized.num_rows, 28);
        assert_eq!(resized.num_cols, 90);

        session.write_str("printf 'CRESO_PTY_OK\\n'\r")?;

        let deadline = Instant::now() + Duration::from_secs(3);
        let mut saw_marker = false;
        while Instant::now() < deadline {
            let snap = session.snapshot();
            let full_text: String = snap
                .rows
                .iter()
                .flat_map(|row| row.spans.iter().map(|span| span.text.as_str()))
                .collect();
            if full_text.contains("CRESO_PTY_OK") {
                saw_marker = true;
                break;
            }
            thread::sleep(Duration::from_millis(25));
        }

        assert!(saw_marker, "expected PTY output to contain CRESO_PTY_OK");

        session.scroll_by(5);
        session.scroll_to_bottom();
        assert_eq!(session.snapshot().scrollback_offset, 0);

        session.clear();
        drop(session);
        Ok(())
    }

    #[test]
    fn dropping_a_live_session_does_not_wait_for_the_shell()
    -> Result<(), Box<dyn std::error::Error>> {
        let session = match TerminalSession::spawn(None, 24, 80) {
            Ok(session) => session,
            Err(TerminalError::PtyOpen(reason) | TerminalError::SpawnShell(reason)) => {
                debug!(%reason, "skipping PTY drop test in restricted sandbox");
                return Ok(());
            }
            Err(err) => return Err(Box::new(err)),
        };
        let started = Instant::now();
        drop(session);
        // An inline `portable-pty` kill sleeps at least 50 ms before re-checking the child.
        assert!(started.elapsed() < Duration::from_millis(40));
        Ok(())
    }
}
