//! The manager and a client for the tests with real processes.
//!
//! As the manager (`--chat-manager`) it answers what the tests ask it. `client` connects, sends
//! every line of its input as a message, and prints what happens, one line for each event. `work` is
//! a program that runs until it is ended, `work twice` starts one more.

use std::collections::HashMap;
use std::error::Error;
use std::fs::OpenOptions;
use std::io::{self, BufRead as _, Write as _};
use std::path::PathBuf;
use std::process::{Command, ExitCode};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use creso_manager::{
    ClientEvent, Connector, Greeting, Launch, Left, Manager, Message, Options, Peer, Place,
    SendError, Service, Tied, Work, WorkGuard, manager_requested, serve,
};
use serde_json::{Value, json};

fn main() -> ExitCode {
    let result = if manager_requested() {
        run_manager()
    } else if std::env::args().nth(1).as_deref() == Some("work") {
        work()
    } else {
        run_client()
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            // Nobody reads it when the test is over.
            let _ = writeln!(io::stdout(), "error {err}");
            ExitCode::FAILURE
        }
    }
}

fn folder() -> Result<PathBuf, Box<dyn Error>> {
    Ok(std::env::var_os("PROBE_DIR").ok_or("no PROBE_DIR")?.into())
}

fn greeting() -> Result<Greeting, Box<dyn Error>> {
    let mut greeting = Greeting::own(&["probe"]);
    if let Ok(protocol) = std::env::var("PROBE_PROTOCOL") {
        greeting.protocol = protocol.parse()?;
    }
    if let Ok(release) = std::env::var("PROBE_RELEASE") {
        greeting.release = release;
    }
    Ok(greeting)
}

/// Adds a line to a file of the test.
fn note(name: &str, line: &str) -> Result<(), Box<dyn Error>> {
    let path = folder()?.join(name);
    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    file.write_all(format!("{line}\n").as_bytes())?;
    Ok(())
}

fn work() -> Result<(), Box<dyn Error>> {
    let second = std::env::args()
        .nth(2)
        .map(|_| Command::new(std::env::current_exe()?).arg("work").spawn())
        .transpose()?;
    note("working", &std::process::id().to_string())?;
    thread::sleep(Duration::from_mins(10));
    drop(second);
    Ok(())
}

fn run_manager() -> Result<(), Box<dyn Error>> {
    let pid = std::process::id().to_string();
    note("started", &pid)?;
    let mut options = Options::new(Place::in_folder(&folder()?.join("m")), greeting()?);
    if std::env::var_os("PROBE_ENDS_WITH_CLIENTS").is_some() {
        options.goes_on_alone = false;
    }
    let served = serve(options, |manager| {
        note("served", &pid).map_err(|err| io::Error::other(err.to_string()))?;
        Ok(Probe {
            manager: manager.clone(),
            panics: Mutex::default(),
            work: Mutex::default(),
            tied: Mutex::default(),
        })
    });
    note("ended", &format!("{pid} {served:?}"))
}

/// A field of a message, or `null`.
fn field<'a>(value: &'a Value, name: &str) -> &'a Value {
    value.get(name).unwrap_or(&Value::Null)
}

/// Asks for more memory than there can be.
fn panic_now() {
    drop(Vec::<u8>::with_capacity(usize::MAX));
}

struct Probe {
    manager: Manager,
    /// The client that made it panic.
    panics: Mutex<Option<u64>>,
    work: Mutex<HashMap<String, WorkGuard>>,
    tied: Mutex<Vec<Tied>>,
}

impl Probe {
    fn answer(&self, client: &Peer, body: &Value) -> Result<Option<Value>, Box<dyn Error>> {
        let mut work = self.work.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(title) = field(body, "begin").as_str() {
            let guard = self.manager.begin_work(Work::new("answer", title))?;
            work.insert(title.to_owned(), guard);
        } else if let Some(title) = field(body, "finish").as_str() {
            work.remove(title);
        } else if let Some(command) = field(body, "run").as_array() {
            let mut words = command.iter().filter_map(Value::as_str);
            let mut command = Command::new(words.next().ok_or("no program")?);
            let program = self.manager.children().spawn(command.args(words))?;
            return Ok(Some(json!({ "started": program.id() })));
        } else if let Some(command) = field(body, "tie").as_array() {
            let mut words = command.iter().filter_map(Value::as_str);
            let mut command = Command::new(words.next().ok_or("no program")?);
            command.args(words);
            #[cfg(unix)]
            std::os::unix::process::CommandExt::process_group(&mut command, 0);
            let mut child = command.spawn()?;
            let id = child.id();
            let tied = self.manager.children().tie(&mut child)?;
            let mut all = self.tied.lock().unwrap_or_else(PoisonError::into_inner);
            all.push(tied);
            return Ok(Some(json!({ "started": id })));
        } else if field(body, "panic") == true {
            *self.panics.lock().unwrap_or_else(PoisonError::into_inner) = Some(client.id());
            panic_now();
        } else if let Some(count) = field(body, "flood").as_u64() {
            let text = Value::String("x".repeat(64 * 1024));
            let accepted = (0..count)
                .take_while(|_| !matches!(client.sender().send(text.clone()), Err(SendError::Full)))
                .count();
            note("accepted", &accepted.to_string())?;
            return Ok(None);
        }
        Ok(Some(json!({
            "pid": std::process::id(),
            "session": session(),
            "echo": field(body, "echo"),
        })))
    }
}

#[cfg(unix)]
fn session() -> Option<i32> {
    Some(rustix::process::getsid(None).ok()?.as_raw_nonzero().get())
}

#[cfg(windows)]
const fn session() -> Option<i32> {
    None
}

impl Service for Probe {
    /// Fails like [`Self::message`] does, in the middle of its panic.
    fn left(&self, client: &Arc<Peer>, _why: &Left) {
        if self
            .panics
            .lock()
            .is_ok_and(|panics| *panics == Some(client.id()))
        {
            panic_now();
        }
    }

    fn message(&self, client: &Arc<Peer>, message: Message) {
        let attachments = message.attachments.into_iter().map(Arc::from).collect();
        let sent = match self.answer(client, &message.body) {
            Ok(Some(answer)) => client.sender().send_with(answer, attachments),
            Ok(None) => return,
            Err(err) => client.sender().send(json!({ "error": err.to_string() })),
        };
        // The client may be gone by now.
        let _ = sent;
    }

    fn room(&self, client: &Arc<Peer>) {
        let _ = client.sender().send(json!("room"));
    }
}

fn run_client() -> Result<(), Box<dyn Error>> {
    let place = Place::in_folder(&folder()?.join("m"));
    let connector = Connector::new(place, greeting()?, Launch::own()?);
    let mut client = connector.connect()?;
    writeln!(io::stdout(), "connected {}", client.manager().release)?;
    let sender = client.sender().clone();
    let input = thread::spawn(move || {
        for line in io::stdin().lock().lines().map_while(Result::ok) {
            if let Ok(body) = serde_json::from_str(&line)
                && sender.send(body).is_err()
            {
                break;
            }
        }
        sender.disconnect();
    });
    while let Some(event) = client.next_blocking() {
        match event {
            ClientEvent::Message(message) => writeln!(io::stdout(), "message {}", message.body)?,
            ClientEvent::Room => writeln!(io::stdout(), "room")?,
            ClientEvent::Closed(why) => writeln!(io::stdout(), "closed {why:?}")?,
        }
    }
    // It may still wait for a line.
    drop(input);
    Ok(())
}
