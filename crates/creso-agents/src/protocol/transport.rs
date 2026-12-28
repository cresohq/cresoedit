use std::io;
use std::sync::mpsc;
use std::thread;

use async_channel::Receiver;

use super::jsonrpc::IncomingRpc;
use crate::{LocalSessionId, SessionCommand};

pub(super) enum SessionInput {
    Command(SessionCommand),
    Rpc(IncomingRpc),
}

/// Merges the chat's commands and the agent's messages into one queue.
///
/// # Errors
///
/// Fails when a forwarding thread cannot start: the session would never hear one of the two.
pub(super) fn multiplex_session_input(
    protocol: &str,
    local_id: LocalSessionId,
    cmd_rx: &Receiver<SessionCommand>,
    incoming_rx: Receiver<IncomingRpc>,
) -> io::Result<mpsc::Receiver<SessionInput>> {
    multiplex_with(protocol, local_id, cmd_rx, incoming_rx, |thread, run| {
        thread.spawn(run).map(drop)
    })
}

type Forwarder = Box<dyn FnOnce() + Send>;

fn multiplex_with(
    protocol: &str,
    local_id: LocalSessionId,
    cmd_rx: &Receiver<SessionCommand>,
    incoming_rx: Receiver<IncomingRpc>,
    spawn: impl Fn(thread::Builder, Forwarder) -> io::Result<()>,
) -> io::Result<mpsc::Receiver<SessionInput>> {
    let (mux_tx, mux_rx) = mpsc::channel();
    let mux_rpc = mux_tx.clone();
    // First: without the other thread it ends with the agent, not with the next command.
    spawn(
        thread::Builder::new().name(format!("creso-{protocol}-rpc-{local_id}")),
        Box::new(move || {
            while let Ok(msg) = incoming_rx.recv_blocking() {
                let is_exit = matches!(msg, IncomingRpc::Exited(_));
                if mux_rpc.send(SessionInput::Rpc(msg)).is_err() || is_exit {
                    break;
                }
            }
        }),
    )?;
    let cmd_rx = cmd_rx.clone();
    spawn(
        thread::Builder::new().name(format!("creso-{protocol}-cmd-{local_id}")),
        Box::new(move || {
            while let Ok(cmd) = cmd_rx.recv_blocking() {
                let is_close = matches!(cmd, SessionCommand::Close);
                if mux_tx.send(SessionInput::Command(cmd)).is_err() || is_close {
                    break;
                }
            }
        }),
    )?;
    Ok(mux_rx)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forwards_each_stream_through_its_terminal_message() -> Result<(), Box<dyn std::error::Error>>
    {
        let (cmd_tx, cmd_rx) = async_channel::unbounded();
        for command in [
            SessionCommand::RefreshUsage,
            SessionCommand::Close,
            SessionCommand::CancelTurn,
        ] {
            cmd_tx.try_send(command)?;
        }
        cmd_tx.close();
        let (rpc_tx, rpc_rx) = async_channel::unbounded();
        for message in [
            IncomingRpc::StderrLine(String::from("before exit")),
            IncomingRpc::Exited(Some(0)),
            IncomingRpc::StderrLine(String::from("after exit")),
        ] {
            rpc_tx.try_send(message)?;
        }
        rpc_tx.close();

        let receiver = multiplex_session_input("test", 1, &cmd_rx, rpc_rx)?;
        let mut commands = Vec::new();
        let mut rpc_messages = Vec::new();
        while let Ok(input) = receiver.recv() {
            match input {
                SessionInput::Command(command) => commands.push(command),
                SessionInput::Rpc(message) => rpc_messages.push(message),
            }
        }
        assert!(matches!(
            commands.as_slice(),
            [SessionCommand::RefreshUsage, SessionCommand::Close]
        ));
        assert!(matches!(
            rpc_messages.as_slice(),
            [IncomingRpc::StderrLine(line), IncomingRpc::Exited(Some(0))] if line == "before exit"
        ));
        Ok(())
    }

    #[test]
    fn a_thread_that_cannot_start_is_an_error() {
        for failing in ["creso-test-rpc-1", "creso-test-cmd-1"] {
            let (_cmd_tx, cmd_rx) = async_channel::unbounded();
            let (_rpc_tx, rpc_rx) = async_channel::unbounded();
            let started = multiplex_with("test", 1, &cmd_rx, rpc_rx, |thread, _run| {
                if format!("{thread:?}").contains(failing) {
                    return Err(io::Error::other("no threads left"));
                }
                Ok(())
            });
            assert!(started.is_err_and(|err| err.to_string() == "no threads left"));
        }
    }
}
