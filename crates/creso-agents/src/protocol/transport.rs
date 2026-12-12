use std::sync::mpsc;
use std::thread;

use async_channel::Receiver;

use super::jsonrpc::IncomingRpc;
use crate::{LocalSessionId, SessionCommand};

pub(super) enum SessionInput {
    Command(SessionCommand),
    Rpc(IncomingRpc),
}

pub(super) fn multiplex_session_input(
    protocol: &str,
    local_id: LocalSessionId,
    cmd_rx: &Receiver<SessionCommand>,
    incoming_rx: Receiver<IncomingRpc>,
) -> mpsc::Receiver<SessionInput> {
    let (mux_tx, mux_rx) = mpsc::channel();
    let mux_cmd = mux_tx.clone();
    let cmd_rx_clone = cmd_rx.clone();
    let _ = thread::Builder::new()
        .name(format!("creso-{protocol}-cmd-{local_id}"))
        .spawn(move || {
            while let Ok(cmd) = cmd_rx_clone.recv_blocking() {
                let is_close = matches!(cmd, SessionCommand::Close);
                if mux_cmd.send(SessionInput::Command(cmd)).is_err() || is_close {
                    break;
                }
            }
        });
    let _ = thread::Builder::new()
        .name(format!("creso-{protocol}-rpc-{local_id}"))
        .spawn(move || {
            while let Ok(msg) = incoming_rx.recv_blocking() {
                let is_exit = matches!(msg, IncomingRpc::Exited(_));
                if mux_tx.send(SessionInput::Rpc(msg)).is_err() || is_exit {
                    break;
                }
            }
        });
    mux_rx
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

        let receiver = multiplex_session_input("test", 1, &cmd_rx, rpc_rx);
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
}
