//! A folder with a manager of its own, and what the tests need to look at processes.

use std::error::Error;
use std::fs;
use std::io::{BufRead as _, BufReader, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use creso_manager::{Client, ClientEvent, Connector, Greeting, Launch, Message, Place};
use serde_json::{Value, json};
use tempfile::TempDir;

pub(crate) type TestResult<T = ()> = Result<T, Box<dyn Error + Send + Sync>>;

pub(crate) const PROBE: &str = env!("CARGO_BIN_EXE_creso-manager-probe");
/// For everything that should take moments. Generous, because many tests run at once.
pub(crate) const SOON: Duration = Duration::from_secs(60);

/// Runs `test` in a fresh folder, at most `limit` long, and makes sure that no process of it is
/// left, however it ended.
pub(crate) fn scene(test: impl FnOnce(&Scene) -> TestResult + Send + 'static) -> TestResult {
    let scene = Scene {
        dir: tempfile::Builder::new()
            .prefix("creso-manager-")
            .tempdir()?,
    };
    let folder = scene.dir.path().to_owned();
    let (sender, result) = mpsc::channel();
    thread::spawn(move || {
        // Dropped before the result is there: the folder must outlive the check below.
        let _ = sender.send((test(&scene), scene));
    });
    let result = result.recv_timeout(Duration::from_secs(150));
    let left = end_all(&folder);
    let (result, scene) = result.map_err(|err| format!("the test hangs or panicked: {err}"))?;
    result?;
    drop(scene);
    match left {
        left if left.is_empty() => Ok(()),
        left => Err(format!("still running: {left:?}").into()),
    }
}

/// Waits for all processes of the test to end and kills those that do not.
fn end_all(folder: &Path) -> Vec<String> {
    let running = || {
        lines(&folder.join("started"))
            .into_iter()
            .filter(|pid| pid.parse().is_ok_and(is_running))
            .chain(mentioning(folder))
            .collect::<Vec<_>>()
    };
    if wait_until(|| running().is_empty()).is_ok() {
        return Vec::new();
    }
    let left = running();
    for pid in left
        .iter()
        .filter_map(|pid| pid.split(' ').next()?.parse().ok())
    {
        kill(pid);
    }
    left
}

/// Processes with the folder of the test in their command line or environment.
#[cfg(target_os = "linux")]
fn mentioning(folder: &Path) -> Vec<String> {
    let folder = folder.to_string_lossy();
    let mut found = Vec::new();
    for process in fs::read_dir("/proc").into_iter().flatten().flatten() {
        let pid = process.file_name().to_string_lossy().into_owned();
        if pid.parse::<u32>().is_err() || pid == std::process::id().to_string() {
            continue;
        }
        let read = |name| {
            let bytes = fs::read(process.path().join(name)).unwrap_or_default();
            String::from_utf8_lossy(&bytes).replace('\0', " ")
        };
        let command = read("cmdline");
        if command.contains(&*folder) || read("environ").contains(&*folder) {
            found.push(format!("{pid} {command}"));
        }
    }
    found
}

#[cfg(not(target_os = "linux"))]
const fn mentioning(_folder: &Path) -> Vec<String> {
    Vec::new()
}

pub(crate) struct Scene {
    dir: TempDir,
}

impl Scene {
    pub(crate) fn folder(&self) -> &Path {
        self.dir.path()
    }

    /// The folder of the manager.
    pub(crate) fn place(&self) -> PathBuf {
        self.folder().join("m")
    }

    /// A program of the given version, whose manager has the same one.
    pub(crate) fn program(&self, protocol: u32, release: &str) -> Connector {
        self.connector(protocol, release, |launch| launch)
    }

    pub(crate) fn connector(
        &self,
        protocol: u32,
        release: &str,
        change: impl FnOnce(Launch) -> Launch,
    ) -> Connector {
        let greeting = Greeting {
            protocol,
            release: release.to_owned(),
            can: Vec::new(),
            program: None,
        };
        let launch = Launch::program(PROBE)
            .env("PROBE_DIR", self.folder())
            .env("PROBE_PROTOCOL", protocol.to_string())
            .env("PROBE_RELEASE", release);
        Connector::new(Place::in_folder(&self.place()), greeting, change(launch))
    }

    pub(crate) fn connect(&self) -> TestResult<Client> {
        Ok(self.program(1, "1.0.0").connect()?)
    }

    /// The process IDs of the managers that got the lock, in order.
    pub(crate) fn managers(&self) -> Vec<String> {
        lines(&self.folder().join("served"))
    }

    /// How managers ended on their own.
    pub(crate) fn ends(&self) -> Vec<String> {
        lines(&self.folder().join("ended"))
    }
}

pub(crate) fn lines(file: &Path) -> Vec<String> {
    let text = fs::read_to_string(file).unwrap_or_default();
    text.lines().map(str::to_owned).collect()
}

/// A client in a process of its own.
pub(crate) struct ClientProcess {
    pub(crate) child: Child,
    input: Option<ChildStdin>,
    output: mpsc::Receiver<String>,
}

impl ClientProcess {
    pub(crate) fn start(scene: &Scene) -> TestResult<Self> {
        let mut command = Command::new(PROBE);
        command.arg("client");
        Self::run(scene, &mut command)
    }

    pub(crate) fn run(scene: &Scene, command: &mut Command) -> TestResult<Self> {
        // Standalone probes speak the same version as Scene::connect, even
        // when the application moves to a newer protocol.
        let mut child = command
            .env("PROBE_DIR", scene.folder())
            .env("PROBE_PROTOCOL", "1")
            .env("PROBE_RELEASE", "1.0.0")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let input = child.stdin.take();
        let output = child.stdout.take().ok_or("no output")?;
        let (sender, lines) = mpsc::channel();
        thread::spawn(move || {
            for line in BufReader::new(output).lines().map_while(Result::ok) {
                if sender.send(line).is_err() {
                    break;
                }
            }
        });
        Ok(Self {
            child,
            input,
            output: lines,
        })
    }

    pub(crate) fn line(&self) -> TestResult<String> {
        Ok(self.output.recv_timeout(SOON)?)
    }

    pub(crate) fn send(&mut self, message: &Value) -> TestResult {
        let input = self.input.as_mut().ok_or("closed")?;
        input.write_all(format!("{message}\n").as_bytes())?;
        Ok(input.flush()?)
    }

    pub(crate) fn ask(&mut self, message: &Value) -> TestResult<Value> {
        self.send(message)?;
        let line = self.line()?;
        let answer = line.strip_prefix("message ").ok_or(line.as_str())?;
        Ok(serde_json::from_str(answer)?)
    }

    /// Closes its input, which ends it.
    pub(crate) fn close(mut self) -> TestResult {
        self.input.take();
        self.child.wait()?;
        Ok(())
    }
}

impl Drop for ClientProcess {
    fn drop(&mut self) {
        // It has ended already unless the test failed.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The next event, or an error when none comes.
pub(crate) fn event(client: &mut Client) -> TestResult<ClientEvent> {
    within(client.next())?.ok_or_else(|| "the connection is over".into())
}

pub(crate) fn within<T>(future: impl Future<Output = T>) -> TestResult<T> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()?;
    Ok(runtime.block_on(async { tokio::time::timeout(SOON, future).await })?)
}

pub(crate) fn message(client: &mut Client) -> TestResult<Message> {
    match event(client)? {
        ClientEvent::Message(message) => Ok(message),
        other => Err(format!("no message: {other:?}").into()),
    }
}

pub(crate) fn ask(client: &mut Client, body: Value) -> TestResult<Value> {
    client.sender().send(body)?;
    Ok(message(client)?.body)
}

/// The process ID of the manager.
pub(crate) fn manager_of(client: &mut Client) -> TestResult<u32> {
    let pid = field(&ask(client, json!({}))?, "pid")
        .as_u64()
        .ok_or("no pid")?;
    Ok(u32::try_from(pid)?)
}

pub(crate) fn wait_until(done: impl Fn() -> bool) -> TestResult {
    let deadline = Instant::now() + SOON;
    while !done() {
        if Instant::now() > deadline {
            return Err("waited too long".into());
        }
        thread::sleep(Duration::from_millis(5));
    }
    Ok(())
}

#[cfg(unix)]
pub(crate) fn is_running(pid: u32) -> bool {
    // Ended processes that nobody has waited for yet do not count.
    let state = Command::new("ps")
        .args(["-o", "stat=", "-p", &pid.to_string()])
        .output();
    state.is_ok_and(|state| state.stdout.first().is_some_and(|state| *state != b'Z'))
}

#[cfg(windows)]
pub(crate) fn is_running(pid: u32) -> bool {
    let found = Command::new("tasklist")
        .args(["/nh", "/fo", "csv", "/fi", &format!("PID eq {pid}")])
        .output();
    found.is_ok_and(|found| String::from_utf8_lossy(&found.stdout).contains(&format!("\"{pid}\"")))
}

/// Ends the process without giving it a chance to do anything.
pub(crate) fn kill(pid: u32) {
    let pid = pid.to_string();
    let mut command = if cfg!(windows) {
        let mut command = Command::new("taskkill");
        command.args(["/f", "/pid", &pid]);
        command
    } else {
        let mut command = Command::new("kill");
        command.args(["-9", &pid]);
        command
    };
    // The tests see whether it worked.
    let _ = command.stdout(Stdio::null()).stderr(Stdio::null()).status();
}

/// A field of an answer, or `null`.
pub(crate) fn field<'a>(value: &'a Value, name: &str) -> &'a Value {
    value.get(name).unwrap_or(&Value::Null)
}
