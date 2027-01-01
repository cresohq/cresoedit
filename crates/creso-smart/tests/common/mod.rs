//! A computer with a Remote Companion and Smart Connect, and a program that connects to it.

use std::error::Error;
use std::time::{Duration, Instant};

use async_channel::Receiver;
use creso_chats_client::computers::{
    Address, ComputerEvent, ComputerLine, ComputerState, Path, Token, Visitor, connect,
    pair_invited,
};
use creso_chats_client::protocol::{FromComputer, SpokenVersion, ToComputer, Welcome};
use creso_remote::{
    ComputerCaller, RemoteBridge, RemoteCommand, RemoteServerConfig, RemoteServerHandle,
};

pub(crate) type TestResult<T = ()> = Result<T, Box<dyn Error>>;

/// macOS may hold up the start of a thread for long.
const SOON: Duration = Duration::from_secs(60);

/// Waits until `look` finds something.
pub(crate) fn until<T>(what: &str, mut look: impl FnMut() -> Option<T>) -> TestResult<T> {
    let end = Instant::now() + SOON;
    while Instant::now() < end {
        if let Some(found) = look() {
            return Ok(found);
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    Err(format!("{what}: nothing").into())
}

pub(crate) fn next<T>(from: &Receiver<T>) -> TestResult<T> {
    let mut closed = false;
    let next = until("the next event", || match from.try_recv() {
        Ok(next) => Some(Some(next)),
        Err(async_channel::TryRecvError::Closed) => {
            closed = true;
            Some(None)
        }
        Err(async_channel::TryRecvError::Empty) => None,
    })?;
    next.ok_or_else(|| "nothing comes any more".into())
}

pub(crate) struct Computer {
    pub(crate) bridge: RemoteBridge,
    relay: String,
    pub(crate) port: u16,
    /// Dropping it ends the server.
    pub(crate) server: Option<RemoteServerHandle>,
    _folder: tempfile::TempDir,
}

pub(crate) fn visitor(label: &str) -> Visitor {
    Visitor {
        label: label.into(),
        id: Some("0123456789abcdef".into()),
    }
}

impl Computer {
    pub(crate) fn new(relay: &str, key: Option<&str>) -> TestResult<Self> {
        let folder = tempfile::tempdir()?;
        if let Some(key) = key {
            let place = folder.path().join("smart-connect");
            std::fs::create_dir_all(&place)?;
            std::fs::write(place.join("identity.key"), key)?;
        }
        let bridge = RemoteBridge::new(folder.path().join("devices.json"), true);
        let mut computer = Self {
            bridge,
            relay: relay.to_owned(),
            port: 0,
            server: None,
            _folder: folder,
        };
        computer.start()?;
        Ok(computer)
    }

    pub(crate) fn start(&mut self) -> TestResult {
        let config = RemoteServerConfig {
            bind_addr: "127.0.0.1".into(),
            port: self.port,
            public_url: None,
            smart_relay: Some(self.relay.clone()),
        };
        let server = RemoteServerHandle::start(&config, self.bridge.clone())?;
        self.port = server.bound_addr().port();
        self.server = Some(server);
        Ok(())
    }

    pub(crate) fn invites(&self) -> TestResult<String> {
        self.bridge.start_pairing()?;
        until("an invitation", || self.bridge.invitation())
    }

    pub(crate) fn paired(&self) -> TestResult<(Address, Token)> {
        let (address, admission) = pair_invited(&self.invites()?, &visitor("Laptop"))?;
        Ok((address, admission.token))
    }

    /// Greets the program that connects.
    pub(crate) fn greets(&self) -> TestResult<ComputerCaller> {
        let RemoteCommand::OpenComputer(caller) = next(&self.bridge.command_receiver())? else {
            return Err("something else than a computer".into());
        };
        let FromComputer::Enter(_) = serde_json::from_str(&next(&caller.incoming)?)? else {
            return Err("no greeting".into());
        };
        let welcome = ToComputer::Welcome(Welcome {
            version: SpokenVersion::own(),
            heard: None,
            done: Vec::new(),
        });
        let welcome = serde_json::to_string(&welcome)?;
        caller.outgoing.send_blocking(welcome)?;
        Ok(caller)
    }
}

pub(crate) struct Program {
    pub(crate) line: ComputerLine,
    pub(crate) events: Receiver<ComputerEvent>,
}

impl Program {
    pub(crate) fn connects(address: &Address, token: &Token) -> TestResult<Self> {
        let (line, events) = connect("a1", address.clone(), token.clone())?;
        Ok(Self { line, events })
    }

    /// The next path that is known, or the next time none is.
    pub(crate) fn path(&self) -> TestResult<Option<Path>> {
        loop {
            if let ComputerEvent::Path(path) = next(&self.events)? {
                return Ok(path);
            }
        }
    }

    pub(crate) fn is(&self, state: &ComputerState) -> TestResult {
        loop {
            match next(&self.events)? {
                ComputerEvent::State(now) if now == *state => return Ok(()),
                ComputerEvent::State(ComputerState::Revoked) => return Err("revoked".into()),
                _ => {}
            }
        }
    }
}
