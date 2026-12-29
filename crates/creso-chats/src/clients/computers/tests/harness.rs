//! A chat manager with a paired computer, and the program there, without a network.

use std::path::PathBuf;

use async_channel::{Receiver, Sender};
use creso_chats_client::copy::{Applied, ChatsCopy};
use creso_chats_client::protocol::{
    Answer, ChatAction, ChatSettings, Command, EditorChange, Enters, FromComputer, SpokenVersion,
    ToComputer, ToLogic, Welcome,
};
use creso_remote::{ComputerCaller, RemoteBridge, RemoteCommand};

use super::super::super::tests::client::TestResult;
use super::super::super::tests::connections::Stage;
use super::super::guests;
use crate::agent_registry::AgentRegistry;
use crate::clients;
use crate::phone::Phone;
use crate::words::ChatError;

pub(super) const DEVICE: &str = "laptop";

/// A chat manager with a paired computer.
pub(super) struct Host {
    pub(super) stage: Stage,
    pub(super) bridge: RemoteBridge,
    _devices: tempfile::TempDir,
}

/// The connection of a computer.
pub(super) struct Line {
    pub(super) says: Sender<String>,
    pub(super) hears: Receiver<String>,
}

/// A program on another computer.
pub(super) struct Computer {
    pub(super) copy: ChatsCopy,
    pub(super) session: String,
    pub(super) line: Line,
    pub(super) welcome: Welcome,
    /// The number of the last message.
    pub(super) said: u64,
    /// What it sent, as its connection keeps it.
    pub(super) kept: Vec<(u64, ToLogic)>,
}

impl Host {
    pub(super) fn new() -> TestResult<Self> {
        let devices = tempfile::tempdir()?;
        let file = devices.path().join("devices.json");
        let device = serde_json::json!({
            "id": DEVICE, "label": "Laptop", "token_hash": "00",
            "created_at_secs": 1, "last_seen_at_secs": 1,
        });
        let store = serde_json::json!({ "schema_version": 1, "devices": [device] });
        std::fs::write(&file, store.to_string())?;
        let bridge = RemoteBridge::new(file, true);
        let stage = Stage::new()?;
        stage.host.update(|cx| {
            Phone::init(|_| None, cx);
            Phone::use_bridge(&bridge, cx);
        });
        Ok(Self {
            stage,
            bridge,
            _devices: devices,
        })
    }

    /// Connects and says `first`.
    pub(super) fn line(&self, first: &str) -> TestResult<Line> {
        self.line_with(first, async_channel::unbounded())
    }

    /// Connects with `(outgoing, hears)` as the way to the computer.
    pub(super) fn line_with(
        &self,
        first: &str,
        (outgoing, hears): (Sender<String>, Receiver<String>),
    ) -> TestResult<Line> {
        let (says, incoming) = async_channel::unbounded();
        says.try_send(first.to_owned())?;
        let caller = ComputerCaller {
            device_id: DEVICE.into(),
            incoming,
            outgoing,
        };
        let command = RemoteCommand::OpenComputer(caller);
        self.stage.host.update(|cx| Phone::hear(command, cx));
        self.stage.host.run_until_parked();
        Ok(Line { says, hears })
    }

    pub(super) fn enter(&self, copy: &ChatsCopy, session: &str) -> TestResult<(Line, Welcome)> {
        let enters = FromComputer::Enter(Enters {
            version: SpokenVersion::own(),
            session: session.into(),
            got: copy.received(),
            unanswered: copy.unanswered(),
        });
        let line = self.line(&serde_json::to_string(&enters)?)?;
        match serde_json::from_str(&line.hears.try_recv()?)? {
            ToComputer::Welcome(welcome) => Ok((line, welcome)),
            other @ ToComputer::Changes(_) => Err(format!("{other:?}").into()),
        }
    }

    pub(super) fn connect(&self, session: &str) -> TestResult<Computer> {
        let copy = ChatsCopy::default();
        let (line, welcome) = self.enter(&copy, session)?;
        let mut computer = Computer {
            copy,
            session: session.into(),
            line,
            welcome,
            said: 0,
            kept: Vec::new(),
        };
        self.exchange(&mut computer)?;
        Ok(computer)
    }

    /// Connects again after a lost connection, and sends again what did not arrive.
    pub(super) fn come_back(&self, computer: &mut Computer) -> TestResult {
        let (line, welcome) = self.enter(&computer.copy, &computer.session)?;
        (computer.line, computer.welcome) = (line, welcome);
        if let Some(heard) = computer.welcome.heard {
            for (n, message) in computer.kept.iter().filter(|(n, _)| *n > heard) {
                computer.send(*n, message)?;
            }
        }
        Ok(())
    }

    /// Carries everything both ways until both are silent.
    pub(super) fn exchange(&self, computer: &mut Computer) -> TestResult<Vec<Applied>> {
        let mut all = Vec::new();
        loop {
            computer.speak()?;
            self.stage.host.run_until_parked();
            let mut silent = true;
            while let Ok(message) = computer.line.hears.try_recv() {
                silent = false;
                let ToComputer::Changes(batch) = serde_json::from_str(&message)? else {
                    return Err("a second welcome".into());
                };
                let answers = computer.copy.apply_answers(batch);
                all.push(answers.unwrap_or_else(|batch| computer.copy.apply(batch)));
            }
            if silent {
                return Ok(all);
            }
        }
    }

    /// Asks for something and returns the answer.
    pub(super) fn ask(
        &self,
        computer: &mut Computer,
        command: Command,
    ) -> TestResult<Result<Answer, ChatError>> {
        let number = computer.copy.request(command)?;
        let applied = self.exchange(computer)?;
        let mut replies = applied.into_iter().flat_map(|applied| applied.replies);
        let reply = replies.find(|(request, _)| *request == number);
        Ok(reply.ok_or("no answer")?.1)
    }

    pub(super) fn chat(&self, chat_id: &str, action: ChatAction) -> Command {
        Command::Chat {
            project: self.stage.project.clone(),
            chat_id: chat_id.into(),
            action,
        }
    }

    /// An editor with these settings.
    pub(super) fn editor(&self, change: impl FnOnce(&mut ChatSettings)) -> clients::ClientId {
        let mut settings = ChatSettings::default();
        change(&mut settings);
        self.stage.host.update(|cx| {
            let editor = clients::connect(cx);
            let about = vec![EditorChange::Settings(settings)];
            clients::receive(editor, ToLogic::Editor(about), cx);
            editor
        })
    }

    pub(super) fn guests(&self) -> usize {
        self.stage.host.update(|cx| guests(cx))
    }

    /// A project that is loaded, but no window shows it and it is not always available.
    pub(super) fn hidden_project(&self) -> TestResult<PathBuf> {
        let hidden = self.stage.project.join("hidden");
        std::fs::create_dir(&hidden)?;
        self.stage.host.update(|cx| {
            cx.update_global::<AgentRegistry, _>(|registry, _| {
                registry.ensure_workspace_mut(&hidden, false);
            });
        });
        self.stage.host.run_until_parked();
        Ok(hidden)
    }
}

impl Computer {
    pub(super) fn send(&self, n: u64, message: &ToLogic) -> TestResult {
        let says = message.clone();
        let message = FromComputer::Says { n, says };
        self.line.says.try_send(serde_json::to_string(&message)?)?;
        Ok(())
    }

    /// Keeps what the copy wants to say, and returns how much was kept before.
    pub(super) fn keep(&mut self) -> usize {
        let before = self.kept.len();
        for message in self.copy.take_outgoing() {
            self.said += 1;
            self.kept.push((self.said, message));
        }
        before
    }

    pub(super) fn speak(&mut self) -> TestResult {
        let before = self.keep();
        for (n, message) in self.kept.iter().skip(before) {
            self.send(*n, message)?;
        }
        Ok(())
    }

    /// The connection breaks: nobody hears the rest.
    pub(super) fn lose(&self) {
        self.line.says.close();
        self.line.hears.close();
        drop(self.copy.take_outgoing());
    }
}
