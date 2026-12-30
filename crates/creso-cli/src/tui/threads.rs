//! The threads that feed the event loop of the terminal UI.

use std::io;
use std::path::PathBuf;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use creso_projects::{DEFAULT_MAX_INDEX_ENTRIES, scan_project_files};
#[cfg(not(windows))]
use crossterm::event;

use super::LoopMessage;
use crate::signals;

/// Starts everything the event loop waits for. Without one of these threads the chat would hang,
/// so the caller ends it with the error.
pub(super) fn start(tx: mpsc::Sender<LoopMessage>) -> io::Result<()> {
    let signal = tx.clone();
    signals::listen(move || {
        // The chat may have ended meanwhile.
        let _ = signal.send(LoopMessage::Signal);
    })?;
    read_terminal(tx.clone())?;
    tick(tx)
}

/// Reads the files of the project at `root` for the `@` suggestions, without ignored ones.
pub(super) fn read_files(root: PathBuf, tx: mpsc::Sender<LoopMessage>) -> io::Result<()> {
    thread::Builder::new()
        .name(String::from("creso-tui-files"))
        .spawn(move || {
            let files = scan_project_files(&root, DEFAULT_MAX_INDEX_ENTRIES, true);
            // The chat may have ended meanwhile.
            let _ = tx.send(LoopMessage::Files(files));
        })
        .map(drop)
}

fn read_terminal(tx: mpsc::Sender<LoopMessage>) -> io::Result<()> {
    thread::Builder::new()
        .name(String::from("creso-tui-input"))
        .spawn(move || {
            #[cfg(not(windows))]
            while let Ok(event) = event::read() {
                if tx.send(LoopMessage::Term(event)).is_err() {
                    break;
                }
            }
            #[cfg(windows)]
            if let Err(err) =
                super::console_keys::read(|event| tx.send(LoopMessage::Term(event)).is_ok())
            {
                tracing::warn!(%err, "Could not read the keys of the console");
            }
        })
        .map(drop)
}

fn tick(tx: mpsc::Sender<LoopMessage>) -> io::Result<()> {
    thread::Builder::new()
        .name(String::from("creso-tui-tick"))
        .spawn(move || {
            loop {
                thread::sleep(Duration::from_millis(120));
                if tx.send(LoopMessage::Tick).is_err() {
                    break;
                }
            }
        })
        .map(drop)
}
