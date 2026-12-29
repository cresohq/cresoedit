//! Real processes: `cresocli` in several terminals, the chat manager it starts, and an agent
//! (`agent.sh`). Everything is in a folder of its own.

#![cfg(unix)]
use std::error::Error;
use std::fs::{self, Permissions};
use std::io::{BufRead as _, BufReader, Read, Write as _};
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use tempfile::TempDir;

type TestResult = Result<(), Box<dyn Error>>;

const LIMIT: Duration = Duration::from_secs(20);
const AGENT: &str = include_str!("agent.sh");

/// The folders of one user.
struct User(TempDir);

impl User {
    fn new() -> Result<Self, Box<dyn Error>> {
        let user = Self(tempfile::tempdir()?);
        for folder in ["project/.git", "project/part", "config/cresoedit", "run"] {
            fs::create_dir_all(user.path(folder))?;
        }
        fs::set_permissions(user.path("run"), Permissions::from_mode(0o700))?;
        user.write_program("agent", AGENT)?;
        // `cp` writes it: a file this process has open could not run.
        let program = env!("CARGO_BIN_EXE_cresocli");
        let copied = Command::new("cp")
            .arg(program)
            .arg(user.program())
            .status()?;
        if !copied.success() {
            return Err("not copied".into());
        }
        let agent = user.path("agent");
        let profiles = format!(
            r#"{{"schema_version":1,"default_provider":"cursor","custom_binaries":{{"cursor":"{}"}}}}"#,
            agent.display()
        );
        let config = if cfg!(target_os = "macos") {
            user.path("Library/Application Support/cresoedit")
        } else {
            user.path("config/cresoedit")
        };
        fs::create_dir_all(&config)?;
        fs::write(config.join("agents.json"), profiles)?;
        Ok(user)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.path().join(name)
    }

    fn program(&self) -> PathBuf {
        self.path("cresocli")
    }

    /// Writes a script in one step, so nothing ever runs half of it.
    fn write_program(&self, name: &str, text: &str) -> TestResult {
        let next = self.path("next");
        fs::write(&next, text)?;
        fs::set_permissions(&next, Permissions::from_mode(0o755))?;
        Ok(fs::rename(next, self.path(name))?)
    }

    fn command(&self, folder: &str, args: &[&str]) -> Command {
        let mut command = Command::new(self.program());
        command
            .arg("--plain")
            .args(args)
            .current_dir(self.path(folder))
            .env("HOME", self.0.path())
            .env("PROBE_LOG", self.path("log"))
            .env_remove("DBUS_SESSION_BUS_ADDRESS");
        for (name, folder) in [
            ("XDG_CONFIG_HOME", "config"),
            ("XDG_DATA_HOME", "data"),
            ("XDG_STATE_HOME", "state"),
            ("XDG_CACHE_HOME", "cache"),
            ("XDG_RUNTIME_DIR", "run"),
        ] {
            command.env(name, self.path(folder));
        }
        command
    }

    /// Runs the program with `input` piped in. Returns whether it succeeded and what it printed.
    fn pipe(&self, args: &[&str], input: &str) -> Result<(bool, String), Box<dyn Error>> {
        let mut program = self
            .command("project", args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        if let Some(mut stdin) = program.stdin.take() {
            stdin.write_all(input.as_bytes())?;
        }
        let output = program.wait_with_output()?;
        let text = [output.stdout, output.stderr].concat();
        Ok((
            output.status.success(),
            String::from_utf8_lossy(&text).into_owned(),
        ))
    }

    /// What the agent noted.
    fn log(&self) -> Vec<String> {
        let text = fs::read_to_string(self.path("log")).unwrap_or_default();
        text.lines().map(str::to_owned).collect()
    }

    fn count(&self, line: &str) -> usize {
        self.log().iter().filter(|noted| *noted == line).count()
    }

    fn manager(&self) -> Option<u32> {
        let wanted = format!("{} --chat-manager", self.program().display());
        let output = Command::new("ps")
            .args(["-A", "-ww", "-o", "pid=,stat=,command="])
            .output()
            .ok()?;
        let lines = String::from_utf8_lossy(&output.stdout);
        let line = lines.lines().find(|line| line.contains(&wanted))?;
        let mut fields = line.split_whitespace();
        let pid = fields.next()?.parse().ok()?;
        (!fields.next()?.starts_with('Z')).then_some(pid)
    }
}

/// A test that fails leaves no manager behind that would go on.
impl Drop for User {
    fn drop(&mut self) {
        for _ in 0..50 {
            let Some(manager) = self.manager() else {
                return;
            };
            let _ = kill(manager);
            thread::sleep(Duration::from_millis(20));
        }
    }
}

fn kill(pid: u32) -> std::io::Result<()> {
    let pid = pid.to_string();
    Command::new("kill").args(["-9", &pid]).status().map(drop)
}

/// The program in a terminal that stays open.
struct Terminal {
    program: Child,
    input: Option<ChildStdin>,
    output: Arc<Mutex<String>>,
}

impl Terminal {
    fn open(user: &User, folder: &str, args: &[&str]) -> Result<Self, Box<dyn Error>> {
        let mut program = user
            .command(folder, args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let output = Arc::default();
        if let Some(out) = program.stdout.take() {
            collect(out, &output);
        }
        if let Some(err) = program.stderr.take() {
            collect(err, &output);
        }
        let input = program.stdin.take();
        Ok(Self {
            program,
            input,
            output,
        })
    }

    fn types(&mut self, line: &str) -> TestResult {
        let input = self.input.as_mut().ok_or("no input")?;
        Ok(writeln!(input, "{line}")?)
    }

    fn output(&self) -> String {
        let output = self.output.lock().unwrap_or_else(PoisonError::into_inner);
        output.clone()
    }

    fn shows(&self, part: &str) -> TestResult {
        wait_until(|| self.output().contains(part))
            .map_err(|_| format!("no “{part}” in:\n{}", self.output()).into())
    }

    /// Waits until the program ended.
    fn ends(&mut self) -> Result<bool, Box<dyn Error>> {
        let end = Instant::now() + LIMIT;
        while Instant::now() < end {
            if let Some(status) = self.program.try_wait()? {
                return Ok(status.success());
            }
            thread::sleep(Duration::from_millis(5));
        }
        Err(format!("still runs:\n{}", self.output()).into())
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        let _ = self.program.kill();
        let _ = self.program.wait();
    }
}

fn collect(from: impl Read + Send + 'static, output: &Arc<Mutex<String>>) {
    let output = Arc::clone(output);
    thread::spawn(move || {
        let mut from = BufReader::new(from);
        while let Ok(read) = from.fill_buf().map(<[u8]>::to_vec) {
            if read.is_empty() {
                return;
            }
            from.consume(read.len());
            let text = String::from_utf8_lossy(&read);
            let mut output = output.lock().unwrap_or_else(PoisonError::into_inner);
            output.push_str(&text);
        }
    });
}

fn wait_until(mut done: impl FnMut() -> bool) -> TestResult {
    let end = Instant::now() + LIMIT;
    while !done() {
        if Instant::now() > end {
            return Err("waited too long".into());
        }
        thread::sleep(Duration::from_millis(5));
    }
    Ok(())
}

#[test]
fn piped_input_ends_with_its_answer_and_its_exit_code() -> TestResult {
    let user = User::new()?;
    let (is_ok, output) = user.pipe(&[], "one\ntwo\n")?;
    assert!(is_ok, "{output}");
    for answer in ["Answer to one", "Answer to two"] {
        assert!(output.contains(answer), "{answer}: {output}");
    }

    let (is_ok, output) = user.pipe(&["--continue"], "ask\n")?;
    assert!(is_ok, "{output}");
    assert!(output.contains("the open request was denied"), "{output}");
    assert_eq!(user.count("answer no"), 1);

    user.write_program("agent", "#!/bin/sh\nexit 3\n")?;
    let (is_ok, output) = user.pipe(&[], "three\n")?;
    assert!(!is_ok, "{output}");
    assert!(output.contains("error: "), "{output}");
    Ok(())
}

#[test]
fn two_terminals_share_a_chat_and_a_question_is_answered_once() -> TestResult {
    let user = User::new()?;
    let mut first = Terminal::open(&user, "project", &[])?;
    first.types("hello")?;
    first.shows("Answer to hello")?;
    // The project is the one of the folder above.
    let mut second = Terminal::open(&user, "project/part", &["--continue"])?;
    second.shows("[connected]")?;
    second.types("ask")?;
    first.shows("[message] ask")?;
    first.shows("[permission required] Run it")?;
    second.shows("[permission required] Run it")?;
    first.types("1")?;
    second.shows("pending prompt closed")?;
    second.shows("Thank you")?;
    first.shows("Thank you")?;
    assert_eq!(user.count("answer yes"), 1);
    Ok(())
}

#[test]
fn a_new_chat_in_a_part_of_a_project_works_there() -> TestResult {
    let user = User::new()?;
    let mut first = Terminal::open(&user, "project", &[])?;
    first.types("hello")?;
    first.shows("Answer to hello")?;
    let mut part = Terminal::open(&user, "project/part", &[])?;
    part.types("here")?;
    part.shows("Answer to here")?;
    let agents = user.log();
    let works_there =
        |line: &&String| line.starts_with("agent ") && line.ends_with("/project/part");
    assert_eq!(agents.iter().filter(works_there).count(), 1, "{agents:?}");
    // It is the last chat of the whole project.
    let (_, output) = user.pipe(&["--continue"], "again\n")?;
    assert!(output.contains("Answer to again"), "{output}");
    part.shows("[message] again")?;
    Ok(())
}

#[test]
fn the_agent_goes_on_when_the_terminal_is_closed() -> TestResult {
    let user = User::new()?;
    let mut terminal = Terminal::open(&user, "project", &[])?;
    terminal.types("slow")?;
    wait_until(|| user.count("prompt slow") == 1)?;
    terminal.types("/quit")?;
    assert!(terminal.ends()?);
    terminal.shows("The agent keeps working. `cresocli --continue`")?;
    let mut again = Terminal::open(&user, "project", &["--continue"])?;
    again.shows("Answer to slow")?;
    again.types("more")?;
    again.shows("Answer to more")
}

#[test]
fn a_killed_manager_loses_no_message_and_repeats_none() -> TestResult {
    let user = User::new()?;
    let mut terminal = Terminal::open(&user, "project", &[])?;
    terminal.types("one")?;
    terminal.shows("Answer to one")?;
    let manager = user.manager().ok_or("no manager")?;
    kill(manager)?;
    terminal.types("two")?;
    terminal.shows("Answer to two")?;
    assert_ne!(user.manager(), Some(manager));

    terminal.types("wait")?;
    wait_until(|| user.count("prompt wait") == 1)?;
    kill(user.manager().ok_or("no manager")?)?;
    terminal.shows("its answer stops here")?;
    terminal.types("three")?;
    terminal.shows("Answer to three")?;
    for prompt in ["one", "two", "wait", "three"] {
        assert_eq!(user.count(&format!("prompt {prompt}")), 1, "{prompt}");
    }
    Ok(())
}

#[test]
fn an_update_waits_for_the_agent_and_the_chat_goes_on() -> TestResult {
    let user = User::new()?;
    let mut terminal = Terminal::open(&user, "project", &[])?;
    terminal.types("slow")?;
    wait_until(|| user.count("prompt slow") == 1)?;
    let old = user.manager().ok_or("no manager")?;
    replace(&user.program())?;
    // The next program is the new version, which waits for the agent as well.
    let mut other = Terminal::open(&user, "project", &["--continue"])?;
    terminal.shows("Answer to slow")?;
    wait_until(|| user.manager().is_some_and(|manager| manager != old))?;
    other.types("two")?;
    other.shows("Answer to two")?;
    terminal.shows("Answer to two")?;
    terminal.types("three")?;
    terminal.shows("Answer to three")?;
    for prompt in ["slow", "two", "three"] {
        assert_eq!(user.count(&format!("prompt {prompt}")), 1, "{prompt}");
    }
    Ok(())
}

/// Puts another file in the place of the program, as an update does.
fn replace(program: &Path) -> TestResult {
    let next = program.with_extension("next");
    let copied = Command::new("cp").arg(program).arg(&next).status()?;
    if !copied.success() {
        return Err("not copied".into());
    }
    Ok(fs::rename(next, program)?)
}
