//! The programs, the folders of a user, and what the tests do with them.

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

pub(crate) type TestResult = Result<(), Box<dyn Error>>;

pub(crate) const LIMIT: Duration = Duration::from_secs(60);
pub(crate) const AGENT: &str = include_str!("../agent.sh");

/// The folders of one user.
pub(crate) struct User(TempDir);

impl User {
    pub(crate) fn new() -> Result<Self, Box<dyn Error>> {
        let user = Self(tempfile::tempdir()?);
        for folder in ["project/.git", "project/part", "config/cresoedit", "run"] {
            fs::create_dir_all(user.path(folder))?;
        }
        fs::set_permissions(user.path("run"), Permissions::from_mode(0o700))?;
        user.write_program("agent", AGENT)?;
        // macOS checks every new file for malware before it runs. Copies in many tests at once made
        // the programs wait for more than 20 seconds.
        let program = Path::new(env!("CARGO_BIN_EXE_cresocli"));
        if fs::hard_link(program, user.program()).is_err() {
            copy(program, &user.program())?;
        }
        let agent = user.path("agent");
        let profiles = format!(
            r#"{{"schema_version":1,"default_provider":"cursor","custom_binaries":{{"cursor":"{}"}}}}"#,
            agent.display()
        );
        fs::create_dir_all(user.settings(""))?;
        fs::write(user.settings("agents.json"), profiles)?;
        Ok(user)
    }

    pub(crate) fn path(&self, name: &str) -> PathBuf {
        self.0.path().join(name)
    }

    /// A file in the folder of the settings.
    pub(crate) fn settings(&self, name: &str) -> PathBuf {
        let folder = if cfg!(target_os = "macos") {
            self.path("Library/Application Support/cresoedit")
        } else {
            self.path("config/cresoedit")
        };
        folder.join(name)
    }

    pub(crate) fn program(&self) -> PathBuf {
        self.path("cresocli")
    }

    /// Writes a script in one step, so nothing ever runs half of it.
    pub(crate) fn write_program(&self, name: &str, text: &str) -> TestResult {
        let next = self.path("next");
        fs::write(&next, text)?;
        fs::set_permissions(&next, Permissions::from_mode(0o755))?;
        Ok(fs::rename(next, self.path(name))?)
    }

    pub(crate) fn command(&self, folder: &str, args: &[&str]) -> Command {
        let mut command = Command::new(self.program());
        if args.first() != Some(&"remote") {
            command.arg("--plain");
        }
        command
            .args(args)
            .current_dir(self.path(folder))
            .env("HOME", self.0.path())
            .env("PROBE_LOG", self.path("log"))
            // The CLIs of the person at this computer.
            .env("CRESO_DISABLE_CLI_SEARCH", "1")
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
    pub(crate) fn pipe(
        &self,
        args: &[&str],
        input: &str,
    ) -> Result<(bool, String), Box<dyn Error>> {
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
    pub(crate) fn log(&self) -> Vec<String> {
        let text = fs::read_to_string(self.path("log")).unwrap_or_default();
        text.lines().map(str::to_owned).collect()
    }

    pub(crate) fn count(&self, line: &str) -> usize {
        self.log().iter().filter(|noted| *noted == line).count()
    }

    pub(crate) fn manager(&self) -> Option<u32> {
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

pub(crate) fn kill(pid: u32) -> std::io::Result<()> {
    let pid = pid.to_string();
    Command::new("kill").args(["-9", &pid]).status().map(drop)
}

/// The program in a terminal that stays open.
pub(crate) struct Terminal {
    program: Child,
    input: Option<ChildStdin>,
    output: Arc<Mutex<String>>,
}

impl Terminal {
    pub(crate) fn open(user: &User, folder: &str, args: &[&str]) -> Result<Self, Box<dyn Error>> {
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

    pub(crate) fn types(&mut self, line: &str) -> TestResult {
        let input = self.input.as_mut().ok_or("no input")?;
        Ok(writeln!(input, "{line}")?)
    }

    pub(crate) fn output(&self) -> String {
        let output = self.output.lock().unwrap_or_else(PoisonError::into_inner);
        output.clone()
    }

    pub(crate) fn shows(&self, part: &str) -> TestResult {
        wait_until(|| self.output().contains(part))
            .map_err(|_| format!("no “{part}” in:\n{}", self.output()).into())
    }

    /// Waits until the program ended.
    pub(crate) fn ends(&mut self) -> Result<bool, Box<dyn Error>> {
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

pub(crate) fn collect(from: impl Read + Send + 'static, output: &Arc<Mutex<String>>) {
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

pub(crate) fn wait_until(mut done: impl FnMut() -> bool) -> TestResult {
    let end = Instant::now() + LIMIT;
    while !done() {
        if Instant::now() > end {
            return Err("waited too long".into());
        }
        thread::sleep(Duration::from_millis(5));
    }
    Ok(())
}

/// Puts another file in the place of the program, as an update does.
pub(crate) fn replace(program: &Path) -> TestResult {
    let next = program.with_extension("next");
    copy(program, &next)?;
    Ok(fs::rename(next, program)?)
}

/// `cp` writes it: a file this process has open could not run.
fn copy(program: &Path, to: &Path) -> TestResult {
    let copied = Command::new("cp").arg(program).arg(to).status()?;
    copied
        .success()
        .then_some(())
        .ok_or_else(|| "not copied".into())
}
