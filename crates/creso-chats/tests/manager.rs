//! Editors and the real chat manager, each manager in a process of its own.
#![cfg(unix)]
#![expect(
    clippy::disallowed_methods,
    reason = "tests may block on files and processes"
)]

use std::collections::BTreeMap;
use std::error::Error;
use std::path::{Path, PathBuf};
use std::process::Command as Program;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use async_channel::Receiver;
use creso_agents::{AgentRunState, ChatMessageRole, ProviderId};
use creso_chats_client::clock::Clock;
use creso_chats_client::connection::{self, Connection, LineEnd, LineEvent};
use creso_chats_client::copy::{ChatCopy, ChatsCopy};
use creso_chats_client::project::StoreLoadState;
use creso_chats_client::protocol::{
    Answer, ChatAction, ChatSettings, Command, EditorState, FromLogic, SendMode, StartChat, ToLogic,
};
use creso_chats_client::store::StoreError;
use creso_chats_client::words::ChatError;
use creso_manager::{Connector, Greeting, Launch, PROTOCOL, Place};
use tempfile::TempDir;

type TestResult = Result<(), Box<dyn Error>>;
type Answered = Result<Answer, ChatError>;

const LIMIT: Duration = Duration::from_secs(20);
const PROBE: &str = env!("CARGO_BIN_EXE_creso-chats-probe");

/// The folders of one user.
struct User(TempDir);

impl User {
    fn new() -> Result<Self, Box<dyn Error>> {
        let user = Self(tempfile::tempdir()?);
        std::fs::create_dir(user.project())?;
        Ok(user)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.path().join(name)
    }

    fn project(&self) -> PathBuf {
        // Projects are named by their real path; the temporary folder of macOS is a link.
        let folder = self.0.path().canonicalize();
        folder
            .unwrap_or_else(|_| self.0.path().into())
            .join("project")
    }

    fn data(&self) -> PathBuf {
        if cfg!(target_os = "macos") {
            self.path("Library/Application Support/cresoedit-dev")
        } else {
            self.path("data/cresoedit-dev")
        }
    }

    fn connector(&self, protocol: u32) -> Connector {
        let mut greeting = Greeting::own(&[]);
        greeting.protocol = protocol;
        let mut launch = Launch::program(PROBE)
            .env("PROBE_PLACE", self.path("m"))
            .env("PROBE_LOG", self.path("log"))
            .env("PROBE_PROTOCOL", protocol.to_string())
            .env("HOME", self.0.path());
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

    fn log(&self) -> Vec<String> {
        let text = std::fs::read_to_string(self.path("log")).unwrap_or_default();
        text.lines().map(str::to_owned).collect()
    }

    /// The process that holds the socket.
    fn manager(&self) -> Option<u32> {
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
    fn agents(&self) -> Vec<u32> {
        let log = self.log();
        let started = log.iter().filter_map(|line| line.strip_prefix("agent "));
        let running = processes(PROBE);
        started
            .filter_map(|pid| pid.parse().ok())
            .filter(|pid| running.contains(pid))
            .collect()
    }
}

/// Processes with `words` in their command line.
fn processes(words: &str) -> Vec<u32> {
    let output = Program::new("ps")
        .args(["-A", "-ww", "-o", "pid=,stat=,command="])
        .output();
    let output = output.map_or_default(|output| String::from_utf8_lossy(&output.stdout).into());
    let output: String = output;
    output
        .lines()
        .filter(|line| line.contains(words) && line.contains(PROBE))
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            let pid = fields.next()?.parse().ok()?;
            (!fields.next()?.starts_with('Z')).then_some(pid)
        })
        .collect()
}

fn kill(pid: u32) {
    let done = Program::new("kill").args(["-9", &pid.to_string()]).status();
    assert!(done.is_ok(), "no kill");
}

fn wait_until(what: &str, mut done: impl FnMut() -> bool) -> TestResult {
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
struct Editor {
    line: Connection,
    events: Receiver<LineEvent>,
    copy: ChatsCopy,
    answers: BTreeMap<u64, Answered>,
    waited: bool,
    end: Option<LineEnd>,
}

impl Editor {
    fn start(user: &User) -> Result<Self, Box<dyn Error>> {
        Self::of_version(user, PROTOCOL)
    }

    fn of_version(user: &User, protocol: u32) -> Result<Self, Box<dyn Error>> {
        let (line, events) = connection::connect(user.connector(protocol))?;
        let editor = Self {
            line,
            events,
            copy: ChatsCopy::default(),
            answers: BTreeMap::new(),
            waited: false,
            end: None,
        };
        editor.introduce(user)?;
        Ok(editor)
    }

    /// Connects again after the manager was lost.
    fn start_again(&mut self, user: &User) -> TestResult {
        let lost = self.copy.connection_lost(&ChatError::ManagerLost);
        self.answers.extend(lost.replies);
        (self.line, self.events) = connection::connect(user.connector(PROTOCOL))?;
        self.end = None;
        self.introduce(user)
    }

    fn introduce(&self, user: &User) -> TestResult {
        let profiles = serde_json::from_value(
            serde_json::json!({ "schema_version": 1, "custom_binaries": { "cursor": PROBE } }),
        )?;
        let state = EditorState {
            profiles: Some(Arc::new(profiles)),
            settings: ChatSettings {
                auto_update_clis: false,
                ..ChatSettings::default()
            },
            ..EditorState::default()
        };
        let changes = EditorState::default().changes(&state);
        self.line.say(ToLogic::Editor(changes));
        let project = user.project();
        self.request(Command::OpenProject { project, viewer: 1 })?;
        Ok(())
    }

    fn say(&self) {
        for message in self.copy.take_outgoing() {
            self.line.say(message);
        }
    }

    fn request(&self, command: Command) -> Result<u64, ChatError> {
        let number = self.copy.request(command)?;
        self.say();
        Ok(number)
    }

    /// Hears what there is.
    fn hear(&mut self) {
        while let Ok(event) = self.events.try_recv() {
            match event {
                LineEvent::Said(FromLogic::Changes(batch)) => {
                    let applied = self.copy.apply(batch);
                    self.answers.extend(applied.replies);
                }
                LineEvent::Waiting(report) => self.waited |= report.total > 0,
                LineEvent::Ended(end) => self.end = Some(end),
                LineEvent::Refused(number) => {
                    let refused = self.copy.refuse(number, ChatError::PathNotText);
                    self.answers.extend(refused.replies);
                }
                LineEvent::Connected | LineEvent::Said(FromLogic::Editor(_)) => {}
            }
            self.say();
        }
    }

    fn until(&mut self, what: &str, mut done: impl FnMut(&Self) -> bool) -> TestResult {
        wait_until(what, || {
            self.hear();
            done(self)
        })
    }

    fn answer(&mut self, number: u64) -> Result<Answered, Box<dyn Error>> {
        self.until("an answer", |editor| editor.answers.contains_key(&number))?;
        self.answers
            .remove(&number)
            .ok_or_else(|| "no answer".into())
    }

    fn chat(&self) -> Option<&ChatCopy> {
        self.copy
            .projects()
            .find_map(|(_, project)| project.chats.first())
    }

    fn state(&self) -> Option<AgentRunState> {
        self.chat().map(|chat| chat.run_state)
    }

    fn start_chat(&mut self, user: &User) -> TestResult {
        let project = user.project();
        let chat = StartChat::new(ProviderId::Cursor);
        let (_, number) = self.copy.start(project, chat, "Chat".into())?;
        self.say();
        self.answer(number)??;
        self.read(user)
    }

    /// Gets the transcript of the chat.
    fn read(&mut self, user: &User) -> TestResult {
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

    fn act(&mut self, action: ChatAction) -> Result<u64, Box<dyn Error>> {
        let key = self.chat().ok_or("no chat")?.chat_key;
        let now = Clock {
            now: Instant::now(),
            time: SystemTime::now(),
        };
        let number = self.copy.act(key, action, now)?;
        self.say();
        Ok(number)
    }

    fn send(&mut self, text: &str) -> Result<u64, Box<dyn Error>> {
        self.act(ChatAction::Send {
            text: text.into(),
            attachments: Vec::new(),
            mode: SendMode::Next,
        })
    }

    fn texts(&self, role: ChatMessageRole) -> Vec<String> {
        let messages = self.chat().into_iter().flat_map(|chat| &chat.messages);
        let of_role = messages.filter(|message| message.role == role);
        of_role.map(|message| message.text.clone()).collect()
    }

    fn load_state(&self) -> Option<(StoreLoadState, Option<StoreError>)> {
        let (_, project) = self.copy.projects().next()?;
        Some((project.load_state, project.load_error.clone()))
    }
}

fn is_idle(editor: &Editor) -> bool {
    editor.state() == Some(AgentRunState::Idle)
}

#[test]
fn chats_and_agents_live_in_the_manager_and_end_with_the_last_editor() -> TestResult {
    let user = User::new()?;
    let mut editor = Editor::start(&user)?;
    editor.start_chat(&user)?;
    let sent = editor.send("Hello")?;
    editor.answer(sent)??;
    editor.until("the answer", |editor| {
        editor.texts(ChatMessageRole::Assistant) == ["Answer to Hello"] && is_idle(editor)
    })?;
    assert_eq!(user.agents().len(), 1);
    drop(editor);
    wait_until("the end of the manager", || user.manager().is_none())?;
    assert!(user.agents().is_empty(), "an agent stays behind");

    let mut again = Editor::start(&user)?;
    again.read(&user)?;
    assert_eq!(again.texts(ChatMessageRole::User), ["Hello"]);
    assert_eq!(again.texts(ChatMessageRole::Assistant), ["Answer to Hello"]);
    Ok(())
}

#[test]
fn a_manager_killed_at_any_moment_loses_and_repeats_nothing() -> TestResult {
    const ROUNDS: u64 = 12;
    let user = User::new()?;
    let mut editor = Editor::start(&user)?;
    editor.start_chat(&user)?;
    // A chat is saved with its first message. Killed before that, there is none to come back to.
    let sent = editor.send("first")?;
    editor.answer(sent)??;
    editor.until("the first answer", is_idle)?;
    let mut confirmed = vec![String::from("first")];
    // Different in every run, and in the output when it fails.
    let seed = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)?
        .subsec_micros();
    for round in 0..ROUNDS {
        let text = format!("message-{round}");
        let sent = editor.send(&text)?;
        // Half of them while the message is saved and sent, the others while the agent works.
        let longest = if round % 2 == 0 { 5_000 } else { 40_000 };
        let pause = (u64::from(seed) + round * 7919) % longest;
        let end = Instant::now() + Duration::from_micros(pause);
        while Instant::now() < end {
            editor.hear();
            thread::sleep(Duration::from_micros(200));
        }
        kill(user.manager().ok_or("no manager")?);
        editor.until("the end of the connection", |editor| editor.end.is_some())?;
        assert_eq!(editor.end, Some(LineEnd::Lost));
        editor.start_again(&user)?;
        if matches!(editor.answers.remove(&sent), Some(Ok(_))) {
            confirmed.push(text);
        }
        editor.read(&user)?;
        editor.until("rest", |editor| {
            editor.chat().is_some_and(|chat| !chat.run_state.is_busy())
        })?;
    }
    let chat = editor.chat().ok_or("no chat")?;
    let mut known = editor.texts(ChatMessageRole::User);
    known.extend(chat.prompt_queue.iter().map(|prompt| prompt.text.clone()));
    for text in &confirmed {
        let count = known.iter().filter(|known| *known == text).count();
        assert_eq!(
            count, 1,
            "{text} of {confirmed:?} in {known:?}, seed {seed}"
        );
    }
    let log = user.log();
    for round in 0..ROUNDS {
        let line = format!("prompt message-{round}");
        let count = log.iter().filter(|logged| **logged == line).count();
        assert!(
            count <= 1,
            "{line} reached the agent {count} times, seed {seed}"
        );
    }
    drop(editor);
    wait_until("the end of the manager", || user.manager().is_none())?;
    wait_until("the end of the agents", || user.agents().is_empty())
}

#[test]
fn two_editors_see_the_same_and_only_one_answers_a_question() -> TestResult {
    let user = User::new()?;
    let mut first = Editor::start(&user)?;
    first.start_chat(&user)?;
    let mut second = Editor::start(&user)?;
    second.read(&user)?;
    first.send("ask me")?;
    for editor in [&mut first, &mut second] {
        editor.until("the question", |editor| {
            editor
                .chat()
                .is_some_and(|chat| chat.pending_permission.is_some())
        })?;
    }
    let mut asked = Vec::new();
    for (editor, option) in [(&mut first, "yes"), (&mut second, "no")] {
        let chat = editor
            .chat()
            .and_then(|chat| chat.pending_permission.as_ref());
        let request_id = chat
            .map(|asked| asked.request_id.clone())
            .ok_or("no question")?;
        let option_id = option.into();
        asked.push(editor.act(ChatAction::AnswerPermission {
            request_id,
            option_id,
        })?);
    }
    let mut answers = Vec::new();
    for (editor, number) in [&mut first, &mut second].into_iter().zip(asked) {
        answers.push(editor.answer(number)?);
        editor.until("the end of the turn", |editor| {
            is_idle(editor) && editor.texts(ChatMessageRole::Assistant) == ["Thank you"]
        })?;
    }
    let refused = answers
        .iter()
        .filter(|answer| **answer == Err(ChatError::AlreadyAnswered));
    assert_eq!(refused.count(), 1, "{answers:?}");
    let log = user.log();
    let given = log.iter().filter(|line| line.starts_with("answer "));
    assert_eq!(given.count(), 1, "{log:?}");

    // The chats go on for the other editor when one ends.
    drop(first);
    let sent = second.send("Still there")?;
    second.answer(sent)??;
    second.until("the answer", |editor| {
        editor
            .texts(ChatMessageRole::Assistant)
            .iter()
            .any(|text| text == "Answer to Still there")
    })
}

#[test]
fn a_newer_editor_waits_for_the_agents_and_an_older_one_needs_the_update() -> TestResult {
    let user = User::new()?;
    let mut old = Editor::start(&user)?;
    old.start_chat(&user)?;
    let asked = old.send("ask me")?;
    old.answer(asked)??;
    old.until("the question", |editor| {
        editor
            .chat()
            .is_some_and(|chat| chat.pending_permission.is_some())
    })?;
    // The manager looks for work with a pause.
    thread::sleep(Duration::from_secs(1));

    let mut new = Editor::of_version(&user, PROTOCOL + 1)?;
    new.until("the wait", |editor| editor.waited)?;
    assert!(old.end.is_none(), "the agent works");
    let chat = old.chat().and_then(|chat| chat.pending_permission.as_ref());
    let request_id = chat
        .map(|asked| asked.request_id.clone())
        .ok_or("no question")?;
    old.act(ChatAction::AnswerPermission {
        request_id,
        option_id: "yes".into(),
    })?;
    new.read(&user)?;
    assert_eq!(new.texts(ChatMessageRole::Assistant), ["Thank you"]);
    old.until("the end of the old manager", |editor| editor.end.is_some())?;

    let mut old = Editor::start(&user)?;
    old.until("the refusal", |editor| editor.end.is_some())?;
    assert!(
        matches!(old.end, Some(LineEnd::UpdateThisProgram(_))),
        "{:?}",
        old.end
    );
    Ok(())
}

#[test]
fn chats_of_a_newer_version_stay_as_they_are() -> TestResult {
    let user = User::new()?;
    let folder = user.data().join("chats");
    std::fs::create_dir_all(&folder)?;
    let marker = folder.join("store.json");
    std::fs::write(&marker, r#"{"format":99}"#)?;
    let files = |folder: &Path| std::fs::read_dir(folder).map(Iterator::count);

    let mut editor = Editor::start(&user)?;
    editor.until("the error", |editor| {
        editor
            .load_state()
            .is_some_and(|(_, error)| error == Some(StoreError::NewerVersion))
    })?;
    assert_eq!(std::fs::read_to_string(&marker)?, r#"{"format":99}"#);
    assert_eq!(files(&folder)?, 1);
    Ok(())
}

/// Such folders and files are opened now and then, and the other agents have to go on.
#[test]
fn a_path_that_is_no_text_is_refused_and_ends_nothing() -> TestResult {
    use std::os::unix::ffi::OsStrExt as _;

    let user = User::new()?;
    let mut editor = Editor::start(&user)?;
    editor.start_chat(&user)?;
    let path = PathBuf::from(std::ffi::OsStr::from_bytes(b"/tmp/\xff"));
    let open = Command::OpenProject {
        project: path.clone(),
        viewer: 2,
    };
    let opened = editor.request(open)?;
    assert_eq!(editor.answer(opened)?, Err(ChatError::PathNotText));

    // What only shows at once goes away again.
    let file = creso_agents::ContextAttachment {
        label: String::from("file"),
        path,
        line_range: None,
        snippet: None,
        image: None,
        prompt_skill: false,
        inline_range: None,
    };
    let sent = editor.act(ChatAction::Send {
        text: "lost".into(),
        attachments: vec![file],
        mode: SendMode::Next,
    })?;
    assert_eq!(editor.answer(sent)?, Err(ChatError::PathNotText));
    assert_eq!(editor.texts(ChatMessageRole::User), [] as [&str; 0]);

    let sent = editor.send("Hello")?;
    editor.answer(sent)??;
    editor.until("the answer", |editor| {
        editor.texts(ChatMessageRole::Assistant) == ["Answer to Hello"]
    })?;
    assert_eq!(editor.end, None);
    Ok(())
}
