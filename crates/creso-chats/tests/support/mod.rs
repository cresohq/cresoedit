//! Editors without windows and their real chat manager.

use std::collections::BTreeMap;
use std::error::Error;
use std::fs::{self, Permissions};
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::Command as Program;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use async_channel::Receiver;
use creso_agents::{AgentRunState, ChatMessageRole, ProviderId};
use creso_chats_client::clock::Clock;
use creso_chats_client::connection::{self, Connection, LineEnd, LineEvent};
use creso_chats_client::copy::{ChatCopy, ChatsCopy, News};
use creso_chats_client::project::StoreLoadState;
use creso_chats_client::protocol::{
    Answer, ChatAction, ChatSettings, Command, EditorState, Env, ForEditor, FromLogic, PhoneStatus,
    SendMode, StartChat, ToLogic,
};
use creso_chats_client::store::StoreError;
use creso_chats_client::words::ChatError;
use creso_manager::{Connector, Greeting, Launch, PROTOCOL, Place};
use creso_remote::{Dictation, EditorCall, EditorSays};
use tempfile::TempDir;

pub(crate) type TestResult = Result<(), Box<dyn Error>>;
pub(crate) type Answered = Result<Answer, ChatError>;

pub(crate) const LIMIT: Duration = Duration::from_secs(60);
pub(crate) const PROBE: &str = env!("CARGO_BIN_EXE_creso-chats-probe");

/// The folders of one user.
pub(crate) struct User(pub(crate) TempDir);

impl User {
    pub(crate) fn new() -> Result<Self, Box<dyn Error>> {
        let user = Self(tempfile::tempdir()?);
        std::fs::create_dir(user.project())?;
        Ok(user)
    }

    pub(crate) fn path(&self, name: &str) -> PathBuf {
        self.0.path().join(name)
    }

    pub(crate) fn project(&self) -> PathBuf {
        // Projects are named by their real path; the temporary folder of macOS is a link.
        let folder = self.0.path().canonicalize();
        folder
            .unwrap_or_else(|_| self.0.path().into())
            .join("project")
    }

    pub(crate) fn data(&self) -> PathBuf {
        if cfg!(target_os = "macos") {
            self.path("Library/Application Support/cresoedit-dev")
        } else {
            self.path("data/cresoedit-dev")
        }
    }

    pub(crate) fn connector(&self, protocol: u32) -> Connector {
        self.connector_of(Path::new(PROBE), protocol)
    }

    pub(crate) fn connector_of(&self, program: &Path, protocol: u32) -> Connector {
        let mut greeting = Greeting::own(&[]);
        greeting.protocol = protocol;
        let mut launch = Launch::program(program)
            .env("PROBE_PLACE", self.path("m"))
            .env("PROBE_LOG", self.path("log"))
            .env("PROBE_PROTOCOL", protocol.to_string())
            .env("HOME", self.0.path())
            // The CLIs of the person at this computer.
            .env("CRESO_DISABLE_CLI_SEARCH", "1");
        for (name, folder) in [
            ("XDG_CONFIG_HOME", "config"),
            ("XDG_DATA_HOME", "data"),
            ("XDG_STATE_HOME", "state"),
            ("XDG_CACHE_HOME", "cache"),
        ] {
            launch = launch.env(name, self.path(folder));
        }
        Connector::new(Place::in_folder(&self.path("m")), greeting, launch)
    }

    pub(crate) fn log(&self) -> Vec<String> {
        let text = std::fs::read_to_string(self.path("log")).unwrap_or_default();
        text.lines().map(str::to_owned).collect()
    }

    /// The process that holds the socket.
    pub(crate) fn manager(&self) -> Option<u32> {
        let place = self.path("m");
        processes("--chat-manager").into_iter().find(|pid| {
            let environment = Program::new("ps")
                .args(["eww", "-p", &pid.to_string()])
                .output();
            environment.is_ok_and(|output| {
                String::from_utf8_lossy(&output.stdout).contains(&*place.to_string_lossy())
            })
        })
    }

    /// The agents of this user that still run.
    pub(crate) fn agents(&self) -> Vec<u32> {
        let log = self.log();
        let started = log.iter().filter_map(|line| line.strip_prefix("agent "));
        let running = processes(PROBE);
        started
            .filter_map(|pid| pid.parse().ok())
            .filter(|pid| running.contains(pid))
            .collect()
    }
}

/// A test that fails leaves no manager behind that would go on.
impl Drop for User {
    fn drop(&mut self) {
        for _ in 0..50 {
            let Some(manager) = self.manager() else {
                return;
            };
            let _ = Program::new("kill")
                .args(["-9", &manager.to_string()])
                .status();
            thread::sleep(Duration::from_millis(20));
        }
    }
}

/// Processes with `words` in their command line.
pub(crate) fn processes(words: &str) -> Vec<u32> {
    let output = Program::new("ps")
        .args(["-A", "-ww", "-o", "pid=,stat=,command="])
        .output();
    let output = output.map_or_default(|output| String::from_utf8_lossy(&output.stdout).into());
    let output: String = output;
    output
        .lines()
        .filter(|line| line.contains(words) && line.contains("creso-chats-probe"))
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            let pid = fields.next()?.parse().ok()?;
            (!fields.next()?.starts_with('Z')).then_some(pid)
        })
        .collect()
}

pub(crate) fn kill(pid: u32) {
    let done = Program::new("kill").args(["-9", &pid.to_string()]).status();
    assert!(done.is_ok(), "no kill");
}

pub(crate) fn wait_until(what: &str, mut done: impl FnMut() -> bool) -> TestResult {
    let end = Instant::now() + LIMIT;
    while !done() {
        if Instant::now() > end {
            return Err(format!("waited too long: {what}").into());
        }
        thread::sleep(Duration::from_millis(5));
    }
    Ok(())
}

/// An editor without windows.
pub(crate) struct Editor {
    pub(crate) line: Connection,
    pub(crate) events: Receiver<LineEvent>,
    pub(crate) copy: ChatsCopy,
    pub(crate) answers: BTreeMap<u64, Answered>,
    pub(crate) waited: bool,
    pub(crate) end: Option<LineEnd>,
    /// What the settings show about the phones.
    pub(crate) phone: PhoneStatus,
    environment: Env,
}

impl Editor {
    pub(crate) fn start(user: &User) -> Result<Self, Box<dyn Error>> {
        Self::of_version(user, PROTOCOL)
    }

    pub(crate) fn of_version(user: &User, protocol: u32) -> Result<Self, Box<dyn Error>> {
        Self::of(user, user.connector(protocol), &[])
    }

    /// An editor that is `program` and runs in `environment`.
    pub(crate) fn that_is(
        user: &User,
        program: &Path,
        environment: &[(&str, &str)],
    ) -> Result<Self, Box<dyn Error>> {
        Self::of(user, user.connector_of(program, PROTOCOL), environment)
    }

    fn of(
        user: &User,
        connector: Connector,
        environment: &[(&str, &str)],
    ) -> Result<Self, Box<dyn Error>> {
        let (line, events) = connection::connect(connector)?;
        let editor = Self {
            line,
            events,
            copy: ChatsCopy::default(),
            answers: BTreeMap::new(),
            waited: false,
            end: None,
            phone: PhoneStatus::default(),
            environment: Env(environment
                .iter()
                .map(|(name, value)| ((*name).into(), (*value).into()))
                .collect()),
        };
        editor.introduce(user)?;
        Ok(editor)
    }

    /// Connects again after the manager was lost.
    pub(crate) fn start_again(&mut self, user: &User) -> TestResult {
        self.start_again_with(user, Path::new(PROBE))
    }

    pub(crate) fn start_again_with(&mut self, user: &User, program: &Path) -> TestResult {
        let lost = self.copy.connection_lost(&ChatError::ManagerLost);
        self.answers.extend(lost.replies);
        (self.line, self.events) = connection::connect(user.connector_of(program, PROTOCOL))?;
        self.end = None;
        self.introduce(user)
    }

    pub(crate) fn introduce(&self, user: &User) -> TestResult {
        let profiles = serde_json::from_value(
            serde_json::json!({ "schema_version": 1, "custom_binaries": { "cursor": PROBE } }),
        )?;
        let state = EditorState {
            profiles: Some(Arc::new(profiles)),
            settings: ChatSettings {
                auto_update_clis: false,
                ..ChatSettings::default()
            },
            environment: self.environment.clone(),
            ..EditorState::default()
        };
        let changes = EditorState::default().changes(&state);
        self.line.say(ToLogic::Editor(changes));
        let project = user.project();
        self.request(Command::OpenProject { project, viewer: 1 })?;
        Ok(())
    }

    pub(crate) fn say(&self) {
        for message in self.copy.take_outgoing() {
            self.line.say(message);
        }
    }

    pub(crate) fn request(&self, command: Command) -> Result<u64, ChatError> {
        let number = self.copy.request(command)?;
        self.say();
        Ok(number)
    }

    /// Hears what there is.
    pub(crate) fn hear(&mut self) {
        while let Ok(event) = self.events.try_recv() {
            match event {
                LineEvent::Said(FromLogic::Changes(batch)) => {
                    let applied = self.copy.apply(batch);
                    for news in applied.news {
                        if let News::Phone(status) = news {
                            self.phone = status;
                        }
                    }
                    self.answers.extend(applied.replies);
                }
                LineEvent::Waiting(report) => self.waited |= report.total > 0,
                LineEvent::Ended(end) => self.end = Some(end),
                LineEvent::Refused(number) => {
                    let refused = self.copy.refuse(number, ChatError::PathNotText);
                    self.answers.extend(refused.replies);
                }
                LineEvent::Said(FromLogic::Editor(ForEditor::Phone {
                    number,
                    call: EditorCall::Dictate(Dictation::WriteDown(sound)),
                })) => {
                    let text = format!("{} bytes, last {:?}", sound.0.len(), sound.0.last());
                    let says = EditorSays::Text(Ok(text));
                    self.line.say(ToLogic::Phone { number, says });
                }
                LineEvent::Connected | LineEvent::Said(FromLogic::Editor(_)) => {}
            }
            self.say();
        }
    }

    pub(crate) fn until(&mut self, what: &str, mut done: impl FnMut(&Self) -> bool) -> TestResult {
        wait_until(what, || {
            self.hear();
            done(self)
        })
    }

    pub(crate) fn answer(&mut self, number: u64) -> Result<Answered, Box<dyn Error>> {
        self.until("an answer", |editor| editor.answers.contains_key(&number))?;
        self.answers
            .remove(&number)
            .ok_or_else(|| "no answer".into())
    }

    pub(crate) fn chat(&self) -> Option<&ChatCopy> {
        self.copy
            .projects()
            .find_map(|(_, project)| project.chats.first())
    }

    pub(crate) fn state(&self) -> Option<AgentRunState> {
        self.chat().map(|chat| chat.run_state)
    }

    pub(crate) fn start_chat(&mut self, user: &User) -> TestResult {
        let project = user.project();
        let chat = StartChat::new(ProviderId::Cursor);
        let (_, number) = self.copy.start(project, chat, "Chat".into())?;
        self.say();
        self.answer(number)??;
        self.read(user)
    }

    /// Gets the transcript of the chat.
    pub(crate) fn read(&mut self, user: &User) -> TestResult {
        self.until("the chat", |editor| editor.chat().is_some())?;
        let chats = self.chat().map(|chat| chat.chat_id.clone());
        let read = Command::ReadChats {
            project: user.project(),
            chats: chats.into_iter().collect(),
        };
        let number = self.request(read)?;
        self.answer(number)??;
        let read = self.until("the transcript", |editor| {
            editor.chat().is_some_and(ChatCopy::is_read)
        });
        read.map_err(|error| format!("{error}, loaded: {:?}", self.load_state()).into())
    }

    pub(crate) fn act(&mut self, action: ChatAction) -> Result<u64, Box<dyn Error>> {
        let key = self.chat().ok_or("no chat")?.chat_key;
        let now = Clock {
            now: Instant::now(),
            time: SystemTime::now(),
        };
        let number = self.copy.act(key, action, now)?;
        self.say();
        Ok(number)
    }

    pub(crate) fn send(&mut self, text: &str) -> Result<u64, Box<dyn Error>> {
        self.act(ChatAction::Send {
            text: text.into(),
            attachments: Vec::new(),
            mode: SendMode::Next,
            unasked: false,
        })
    }

    pub(crate) fn texts(&self, role: ChatMessageRole) -> Vec<String> {
        let messages = self.chat().into_iter().flat_map(|chat| &chat.messages);
        let of_role = messages.filter(|message| message.role == role);
        of_role.map(|message| message.text.clone()).collect()
    }

    pub(crate) fn load_state(&self) -> Option<(StoreLoadState, Option<StoreError>)> {
        let (_, project) = self.copy.projects().next()?;
        Some((project.load_state, project.load_error.clone()))
    }
}

/// The program in the folder of the user, where it can be updated. `cp` writes it: a file this
/// process has open would stay open in what other tests start meanwhile, and could not run.
pub(crate) fn installed(user: &User) -> Result<PathBuf, Box<dyn Error>> {
    let path = user.path("creso-chats-probe");
    // macOS checks every new file for malware before it runs. Copies in many tests at once made
    // the next program wait for more than 20 seconds.
    if fs::hard_link(PROBE, &path).is_ok() {
        return Ok(path);
    }
    let copied = Program::new("cp").arg(PROBE).arg(&path).status()?;
    copied
        .success()
        .then_some(path)
        .ok_or_else(|| "not copied".into())
}

/// Puts another program in the place of the one at `path`, as an update does.
pub(crate) fn update(path: &Path) -> TestResult {
    let next = path.with_extension("next");
    fs::write(&next, format!("#!/bin/sh\nexec '{PROBE}' \"$@\"\n"))?;
    fs::set_permissions(&next, Permissions::from_mode(0o755))?;
    Ok(fs::rename(next, path)?)
}

pub(crate) fn is_idle(editor: &Editor) -> bool {
    editor.state() == Some(AgentRunState::Idle)
}
