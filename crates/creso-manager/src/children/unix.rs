//! Process groups, the shell that outlives the manager, and the file for the next one.

use std::collections::HashMap;
use std::fs;
use std::io::{self, Write as _};
use std::os::unix::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};

use rustix::io::Errno;
use rustix::process::{Pid, Signal, WaitId, WaitIdOptions, kill_process_group, waitid};
use tracing::warn;

/// Reads which groups run (`+ 12`, `- 12`) and ends them once its input closes. Only the manager
/// holds the other end, so that happens however the manager ends.
#[cfg(target_os = "linux")]
const BOOT: &str = "/proc/sys/kernel/random/boot_id";

const GUARD: &str = r#"
trap '' HUP INT TERM
groups=
while read -r change group; do
    case $change in
    +) groups="$groups $group" ;;
    -)
        others=
        for other in $groups; do
            [ "$other" = "$group" ] || others="$others $other"
        done
        groups=$others
        ;;
    esac
done
for group in $groups; do kill -9 "-$group"; done
"#;

pub(super) fn prepare(command: &mut Command) {
    command.process_group(0);
}

/// A running group: its leader has not been reaped, so the number belongs to it.
#[derive(Debug)]
pub(super) struct Tie {
    group: Pid,
    /// For the file; found out after the guard knows the group.
    started: Option<String>,
}

impl Tie {
    #[expect(
        clippy::unnecessary_wraps,
        clippy::needless_pass_by_ref_mut,
        reason = "tying a program to a job on Windows can fail and looks whether it ended"
    )]
    pub(super) fn new(child: &mut Child) -> io::Result<Self> {
        Ok(Self {
            group: Pid::from_child(child),
            started: None,
        })
    }

    #[expect(
        clippy::needless_pass_by_ref_mut,
        reason = "ending a job on Windows changes it"
    )]
    pub(super) fn kill(&mut self) {
        end_group(self.group);
    }
}

impl Tie {
    #[expect(clippy::unused_self, reason = "Windows has to change its job")]
    pub(super) fn let_go(self) {}
}

fn end_group(group: Pid) {
    // macOS answers `PERM` when only ended processes are left in the group.
    if let Err(err) = kill_process_group(group, Signal::KILL)
        && !matches!(err, Errno::SRCH | Errno::PERM)
    {
        warn!(%err, "Could not end a program of the chat manager");
    }
}

/// Blocks until `child` has ended, without giving its number free.
#[expect(
    clippy::needless_pass_by_ref_mut,
    reason = "waiting on Windows changes it"
)]
pub(super) fn wait_for_end(child: &mut Child) {
    let options = WaitIdOptions::EXITED | WaitIdOptions::NOWAIT;
    loop {
        match waitid(WaitId::Pid(Pid::from_child(child)), options) {
            Err(Errno::INTR) => {}
            Err(err) => {
                warn!(%err, "Could not wait for a program of the chat manager");
                return;
            }
            Ok(_) => return,
        }
    }
}

/// Makes sure the programs end after the manager was killed.
#[derive(Debug)]
pub(super) struct Keeper {
    file: PathBuf,
    guard: Option<Guard>,
}

#[derive(Debug)]
struct Guard {
    shell: Child,
    input: ChildStdin,
}

impl Keeper {
    /// Ends the programs named in `file`, which an earlier manager and its guard left behind.
    pub(super) fn new(file: PathBuf) -> Self {
        match fs::read_to_string(&file) {
            Ok(record) => {
                for (group, started) in parse_record(&record) {
                    if start_time(group).as_deref() == Some(started)
                        && let Some(group) = i32::try_from(group).ok().and_then(Pid::from_raw)
                    {
                        end_group(group);
                    }
                }
                forget_file(&file);
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound => {}
            Err(err) => warn!(%err, "Could not read which programs were left running"),
        }
        Self { file, guard: None }
    }

    /// Starts the guard before the first program.
    pub(super) fn get_ready(&mut self) {
        if self.guard.is_none() {
            self.guard = Guard::start(&self.file)
                .inspect_err(|err| warn!(%err, "Could not start the guard of the chat manager"))
                .ok();
        }
    }

    pub(super) fn added(&mut self, group: u32, running: &mut HashMap<u32, Tie>) {
        // First, because the manager could be killed at any moment.
        self.tell(&format!("+ {group}\n"), running);
        if let Some(tie) = running.get_mut(&group) {
            tie.started = start_time(group);
        }
        self.write_file(running);
    }

    pub(super) fn removed(&mut self, group: u32, running: &HashMap<u32, Tie>) {
        self.tell(&format!("- {group}\n"), running);
        self.write_file(running);
    }

    fn write_file(&self, running: &HashMap<u32, Tie>) {
        if let Err(err) = fs::write(&self.file, record(running)) {
            warn!(%err, "Could not record which programs the chat manager runs");
        }
    }

    fn tell(&mut self, change: &str, running: &HashMap<u32, Tie>) {
        if let Some(guard) = &mut self.guard
            && guard.input.write_all(change.as_bytes()).is_ok()
        {
            return;
        }
        // Somebody ended the guard: a new one hears about everything that runs.
        if let Some(guard) = self.guard.take() {
            guard.end();
        }
        if running.is_empty() {
            return;
        }
        self.get_ready();
        let all: Vec<_> = running.keys().map(|group| format!("+ {group}\n")).collect();
        if let Some(guard) = &mut self.guard
            && let Err(err) = guard.input.write_all(all.concat().as_bytes())
        {
            warn!(%err, "The guard of the chat manager does not listen");
        }
    }

    /// Ends the guard. It ends what is still in `running`, which did not end so far.
    pub(super) fn finish(&mut self, running: &HashMap<u32, Tie>) {
        if running.is_empty() {
            forget_file(&self.file);
        }
        if let Some(guard) = self.guard.take() {
            guard.end();
        }
    }
}

fn forget_file(file: &Path) {
    if let Err(err) = fs::remove_file(file)
        && err.kind() != io::ErrorKind::NotFound
    {
        warn!(%err, "Could not remove the record of the programs of the chat manager");
    }
}

impl Guard {
    fn start(file: &Path) -> io::Result<Self> {
        let mut shell = Command::new("/bin/sh")
            // The last two only name it in a list of processes.
            .args(["-c", GUARD, "creso-manager-guard"])
            .arg(file)
            .env_clear()
            .current_dir("/")
            // Signals for the group of the manager do not reach it.
            .process_group(0)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        let input = shell.stdin.take().ok_or(io::ErrorKind::BrokenPipe)?;
        Ok(Self { shell, input })
    }

    /// Closes its input and waits: it only has to end the groups it still knows.
    fn end(self) {
        let Self { mut shell, input } = self;
        drop(input);
        if let Err(err) = shell.wait() {
            warn!(%err, "Could not wait for the guard of the chat manager");
        }
    }
}

/// One line per group: its number and when its leader started.
fn record(running: &HashMap<u32, Tie>) -> String {
    running
        .iter()
        .filter_map(|(group, tie)| Some(format!("{group} {}\n", tie.started.as_ref()?)))
        .collect()
}

/// Leaves out a line that was not written to its end.
fn parse_record(record: &str) -> impl Iterator<Item = (u32, &str)> {
    record
        .split_inclusive('\n')
        .filter_map(|line| line.strip_suffix('\n')?.split_once(' '))
        .filter_map(|(group, started)| Some((group.parse().ok()?, started)))
}

/// Tells the time from one start of the computer to the next apart from every other. `None` when
/// the system does not say. May block for a moment.
#[cfg(target_os = "linux")]
#[must_use]
pub fn computer_start() -> Option<String> {
    let boot = fs::read_to_string(BOOT)
        .inspect_err(|err| warn!(%err, "Could not tell when the computer started"));
    Some(boot.ok()?.trim().to_owned())
}

/// Tells the time from one start of the computer to the next apart from every other: the first
/// process starts with it. `None` when the system does not say. May block for a moment.
#[cfg(not(target_os = "linux"))]
#[must_use]
pub fn computer_start() -> Option<String> {
    start_time(1)
}

/// When the process started, in a form that no other process with its number ever has. `None`
/// when there is no such process.
#[cfg(target_os = "linux")]
fn start_time(process: u32) -> Option<String> {
    let read = |path: &str| {
        fs::read_to_string(path)
            .inspect_err(|err| {
                if err.kind() != io::ErrorKind::NotFound {
                    warn!(%err, path, "Could not tell when a program started");
                }
            })
            .ok()
    };
    let boot = read(BOOT)?;
    let stat = read(&format!("/proc/{process}/stat"))?;
    // The name in parentheses may contain anything, so the fields count from its end.
    let (_, fields) = stat.rsplit_once(')')?;
    let ticks = fields.split_whitespace().nth(19)?;
    Some(format!("{} {ticks}", boot.trim()))
}

#[cfg(not(target_os = "linux"))]
fn start_time(process: u32) -> Option<String> {
    let output = Command::new("/bin/ps")
        .args(["-o", "lstart=", "-p"])
        .arg(process.to_string())
        .env_clear()
        .envs([("LC_ALL", "C"), ("TZ", "UTC")])
        .stdin(Stdio::null())
        .output()
        .inspect_err(|err| warn!(%err, "Could not ask when a program started"))
        .ok()?;
    let started = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    (!started.is_empty()).then_some(started)
}

#[cfg(test)]
mod tests {
    use std::error::Error;
    use std::fs;
    use std::io::Write as _;
    use std::os::unix::process::CommandExt as _;
    use std::process::{Command, Stdio};

    use super::{GUARD, Keeper, computer_start, parse_record, start_time};

    #[test]
    fn the_start_of_the_computer_stays_the_same() {
        let start = computer_start();
        assert!(start.as_ref().is_some_and(|start| !start.is_empty()));
        assert_eq!(start, computer_start());
    }

    #[test]
    fn half_a_line_is_not_a_record() {
        let found: Vec<_> = parse_record("12 boot 5\nx y\n13\n14 boot 1").collect();
        assert_eq!(found, [(12, "boot 5")]);
    }

    /// The shells differ in what they accept, and any of them can be `/bin/sh`.
    #[test]
    fn the_guard_works_in_every_shell() -> Result<(), Box<dyn Error>> {
        for shell in ["/bin/sh", "/bin/bash", "/bin/dash"] {
            if !std::path::Path::new(shell).exists() {
                continue;
            }
            let sleeper = || Command::new("sleep").arg("60").process_group(0).spawn();
            let (mut first, mut removed, mut last) = (sleeper()?, sleeper()?, sleeper()?);
            let mut guard = Command::new(shell)
                .args(["-c", GUARD])
                .stdin(Stdio::piped())
                .spawn()?;
            let input = format!(
                "+ {}\n+ {removed}\n+ {}\n- {removed}\n",
                first.id(),
                last.id(),
                removed = removed.id()
            );
            let mut stdin = guard.stdin.take().ok_or("no input")?;
            stdin.write_all(input.as_bytes())?;
            drop(stdin);
            let guard = guard.wait()?;
            let spared = removed.try_wait()?.is_none();
            // Whatever the guard did, nothing is left behind.
            let ended = [&mut first, &mut last].map(|child| {
                std::thread::sleep(std::time::Duration::from_millis(50));
                let ended = matches!(child.try_wait(), Ok(Some(_)));
                let _ = child.kill();
                let _ = child.wait();
                ended
            });
            removed.kill()?;
            removed.wait()?;
            assert!(guard.success(), "{shell}: {guard}");
            assert_eq!(ended, [true, true], "{shell}");
            assert!(spared, "{shell}");
        }
        Ok(())
    }

    #[test]
    fn only_the_recorded_program_is_ended() -> Result<(), Box<dyn Error>> {
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("programs");
        let sleeper = || Command::new("sleep").arg("60").process_group(0).spawn();
        let (mut left_behind, mut other) = (sleeper()?, sleeper()?);
        let started = start_time(left_behind.id()).ok_or("no start time")?;
        let record = format!("{} {started}\n{} long ago\n", left_behind.id(), other.id());
        fs::write(&file, record)?;
        drop(Keeper::new(file.clone()));
        let left_behind = left_behind.wait()?;
        let still_runs = other.try_wait()?.is_none();
        other.kill()?;
        other.wait()?;
        assert!(!left_behind.success());
        assert!(still_runs, "it only has the number of a recorded program");
        assert!(!file.exists());
        Ok(())
    }
}
