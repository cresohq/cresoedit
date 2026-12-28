//! The threads that feed the event loop of the terminal UI.

use std::io;
use std::path::PathBuf;
use std::sync::{Arc, mpsc};
use std::task::{Context, Poll, Wake, Waker};
use std::thread;
use std::time::Duration;

use async_signal::{Signal, Signals};
use creso_agents::AgentHub;
use creso_projects::{DEFAULT_MAX_INDEX_ENTRIES, scan_project_files};
use crossterm::event;
use futures_util::StreamExt as _;

use super::LoopMessage;
use crate::mcp_bridge::IncomingDelegationCall;

/// Starts everything the event loop waits for. Without one of these threads the chat would hang,
/// so the caller ends it with the error.
pub(super) fn start(hub: &AgentHub, tx: mpsc::Sender<LoopMessage>) -> io::Result<()> {
    listen_for_signals(tx.clone())?;
    forward_agent_events(hub, tx.clone())?;
    read_terminal(tx.clone())?;
    tick(tx)
}

/// Passes the delegation calls of the agent's MCP server on to the event loop.
pub(super) fn forward_delegation_calls(
    calls: mpsc::Receiver<IncomingDelegationCall>,
    tx: mpsc::Sender<LoopMessage>,
) -> io::Result<()> {
    thread::Builder::new()
        .name(String::from("creso-tui-mcp"))
        .spawn(move || {
            while let Ok(call) = calls.recv() {
                if tx.send(LoopMessage::Delegation(call)).is_err() {
                    break;
                }
            }
        })
        .map(drop)
}

fn forward_agent_events(hub: &AgentHub, tx: mpsc::Sender<LoopMessage>) -> io::Result<()> {
    let events = hub.event_receiver();
    thread::Builder::new()
        .name(String::from("creso-tui-events"))
        .spawn(move || {
            while let Ok(event) = events.recv_blocking() {
                if tx.send(LoopMessage::Agent(Box::new(event))).is_err() {
                    break;
                }
            }
        })
        .map(drop)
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
            while let Ok(event) = event::read() {
                if tx.send(LoopMessage::Term(event)).is_err() {
                    break;
                }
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

fn listen_for_signals(tx: mpsc::Sender<LoopMessage>) -> io::Result<()> {
    #[cfg(unix)]
    let watched = [Signal::Term, Signal::Int, Signal::Hup];
    #[cfg(not(unix))]
    let watched = [Signal::Int];

    let Ok(mut signals) = Signals::new(watched) else {
        return Ok(());
    };
    thread::Builder::new()
        .name(String::from("creso-tui-signals"))
        .spawn(move || {
            let waker = Waker::from(Arc::new(ThreadUnparker(thread::current())));
            let mut cx = Context::from_waker(&waker);
            loop {
                match signals.poll_next_unpin(&mut cx) {
                    Poll::Ready(Some(Ok(_))) => {
                        let _ = tx.send(LoopMessage::Signal);
                        break;
                    }
                    Poll::Ready(Some(Err(_)) | None) => break,
                    Poll::Pending => thread::park(),
                }
            }
        })
        .map(drop)
}

struct ThreadUnparker(thread::Thread);

impl Wake for ThreadUnparker {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        self.0.unpark();
    }
}
