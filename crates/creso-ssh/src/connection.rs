//! A live, multiplexed SSH connection to one host.
//!
//! CresoEdit starts one OpenSSH master process per host (`ssh -M`), which logs in once with
//! the user's own configuration: aliases, keys, `ssh-agent`, `ProxyJump`, and host key checks
//! from `known_hosts` all apply as on the command line. Every later command (file reads, Git,
//! terminals, agents) reuses that login through its control socket. When the master ends, the
//! commands fail; nothing ever falls back to running locally.
//!
//! OpenSSH for Windows cannot multiplex, so there every command logs in on its own; a password
//! or passphrase typed at the first login answers the later ones (see `direct`).

use std::ffi::OsString;
#[cfg(unix)]
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
#[cfg(unix)]
use std::sync::atomic::AtomicU64;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
#[cfg(unix)]
use std::thread::{self, JoinHandle};
use std::time::Duration;
#[cfg(unix)]
use std::time::Instant;

#[cfg(unix)]
use tracing::debug;
use tracing::{info, warn};

use crate::askpass::AskpassHandler;
#[cfg(unix)]
use crate::askpass::AskpassServer;
use crate::error::SshError;
use crate::host_info::{self, HostInfo};
use crate::quote::{LoginShell, sh_quote};
use crate::runner::{RunOutput, Runner, run_command};
use crate::{control, helper, registry};

#[cfg(windows)]
mod direct;
mod shared;

pub use shared::SharedConnection;
pub(crate) use shared::keep;

/// How long a login may take, including the time the user needs to type a password.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(180);
/// Pause between two readiness checks while the master logs in.
const READY_POLL: Duration = Duration::from_millis(150);
/// Short commands that may run at the same time over one connection.
///
/// OpenSSH servers allow 10 sessions per connection by default (`MaxSessions`); the rest stays
/// free for terminals, agents, and the watcher.
const MAX_CONCURRENT_COMMANDS: usize = 4;

/// Options every `ssh` process of CresoEdit gets. Without a control socket every command logs
/// in on its own, so each one gets the login timeout.
fn common_options(control_path: Option<&Path>) -> Vec<OsString> {
    let mut options = Vec::new();
    match control_path {
        Some(path) => {
            let mut control = OsString::from("ControlPath=");
            control.push(path);
            options.extend([OsString::from("-o"), control]);
        }
        None => options.extend(["-o", "ConnectTimeout=20"].map(OsString::from)),
    }
    options.extend(
        [
            "-o",
            "ServerAliveInterval=15",
            "-o",
            "ServerAliveCountMax=3",
        ]
        .map(OsString::from),
    );
    options
}

/// Counts running short commands so a burst of reads cannot exhaust the server's sessions.
#[derive(Debug, Default)]
struct Permits {
    used: Mutex<usize>,
    freed: Condvar,
}

impl Permits {
    /// Waits for a free slot and takes it.
    fn take(&self) {
        let mut used = self.used.lock().unwrap_or_else(PoisonError::into_inner);
        while *used >= MAX_CONCURRENT_COMMANDS {
            used = self
                .freed
                .wait(used)
                .unwrap_or_else(PoisonError::into_inner);
        }
        *used += 1;
    }

    fn release(&self) {
        let mut used = self.used.lock().unwrap_or_else(PoisonError::into_inner);
        *used = used.saturating_sub(1);
        self.freed.notify_one();
    }

    fn acquire(&self) -> PermitGuard<'_> {
        self.take();
        PermitGuard { permits: self }
    }
}

struct PermitGuard<'a> {
    permits: &'a Permits,
}

impl Drop for PermitGuard<'_> {
    fn drop(&mut self) {
        self.permits.release();
    }
}

/// One of a connection's slots for short commands, held until dropped.
///
/// Code that runs its own command over the connection (Git, file listings) holds one while
/// the command runs, so bursts stay below the server's session limit (`MaxSessions`, 10 by
/// default) next to terminals, agents, and the watcher.
pub struct SessionPermit {
    connection: Arc<Connection>,
}

impl std::fmt::Debug for SessionPermit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SessionPermit")
            .field("host", &self.connection.host)
            .finish()
    }
}

impl SessionPermit {
    /// Reports how the command that held this slot ended (`None`: killed), so the connection
    /// knows whether the host still answers.
    pub fn note_exit(&self, status: Option<i32>) {
        self.connection.note_exit(status);
    }
}

impl Drop for SessionPermit {
    fn drop(&mut self) {
        self.connection.permits.release();
    }
}

/// Numbers the connections of this process, for distinct control sockets.
#[cfg(unix)]
static GENERATION: AtomicU64 = AtomicU64::new(0);

/// A logged-in SSH connection to one host.
pub struct Connection {
    host: String,
    /// The master's control socket; `None` where every command logs in itself (Windows).
    control_path: Option<PathBuf>,
    shell: LoginShell,
    info: Mutex<HostInfo>,
    master: Mutex<Option<Child>>,
    closed: AtomicBool,
    /// The program that logged in, and ends the login.
    owner: shared::Owner,
    /// Without a master: whether the last command could not reach the host.
    unreachable: AtomicBool,
    permits: Permits,
    /// Windows: the prompt channel every login of this connection uses. Closing ends it, so
    /// remembered answers do not outlive the connection.
    #[cfg(windows)]
    prompts: Mutex<Option<direct::Prompts>>,
}

impl std::fmt::Debug for Connection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Connection")
            .field("host", &self.host)
            .field("control_path", &self.control_path)
            .field("shell", &self.shell)
            .finish_non_exhaustive()
    }
}

/// Collects the error output of the master process while it logs in.
#[cfg(unix)]
fn spawn_stderr_reader(child: &mut Child) -> Option<JoinHandle<String>> {
    let mut pipe = child.stderr.take()?;
    thread::Builder::new()
        .name("creso-ssh-master-stderr".into())
        .spawn(move || {
            let mut text = String::new();
            let _ = pipe.read_to_string(&mut text);
            text
        })
        .inspect_err(|err| warn!(%err, "Could not read the messages of ssh"))
        .ok()
}

/// The meaningful last line of `ssh`'s error output.
fn ssh_error_summary(stderr: &str) -> String {
    stderr
        .lines()
        .map(str::trim)
        .rfind(|line| !line.is_empty() && !line.starts_with("Warning: Permanently added"))
        .unwrap_or("ssh exited without a message")
        .to_owned()
}

impl Connection {
    /// Logs in to `host` and returns the shared connection, reusing a live one.
    ///
    /// Prompts for passwords, passphrases, and unknown host keys go to `askpass`; without it,
    /// only non-interactive logins (keys, `ssh-agent`) succeed. `cancel` aborts the login.
    /// Blocking: call it off the UI thread.
    ///
    /// # Errors
    ///
    /// Returns [`SshError::ConnectFailed`] when the login fails or times out,
    /// [`SshError::UnsupportedShell`] for `csh` login shells, [`SshError::Cancelled`] when
    /// `cancel` was set, or an I/O error when `ssh` cannot be started.
    pub fn connect(
        host: &str,
        askpass: Option<AskpassHandler>,
        cancel: &AtomicBool,
    ) -> Result<Arc<Self>, SshError> {
        if !crate::path::is_valid_host(host) {
            return Err(SshError::ConnectFailed {
                host: host.to_owned(),
                detail: "invalid host name".to_owned(),
            });
        }
        // A connection whose last command failed logs in afresh, with new prompts: remembered
        // answers may be the reason. Registering the new one closes the old one.
        if let Some(existing) = registry::get(host)
            && existing.is_reachable()
        {
            return Ok(existing);
        }
        #[cfg(windows)]
        {
            direct::connect(host, askpass, cancel, CONNECT_TIMEOUT)
        }
        #[cfg(unix)]
        Self::connect_master(host, askpass, cancel)
    }

    /// Starts the master process for `host` and waits until its control socket answers.
    #[cfg(unix)]
    fn connect_master(
        host: &str,
        askpass: Option<AskpassHandler>,
        cancel: &AtomicBool,
    ) -> Result<Arc<Self>, SshError> {
        let dir = control::control_dir()?;
        let generation = GENERATION.fetch_add(1, Ordering::Relaxed);
        let control_path = control::control_path(&dir, host, generation);
        let _ = std::fs::remove_file(&control_path);
        let abort = Arc::new((Mutex::new(false), Condvar::new()));
        let server = askpass
            .map(|handler| {
                AskpassServer::start_for_connect(&dir, host, handler, Arc::clone(&abort))
            })
            .transpose()?;

        let mut command = control::ssh_command();
        command
            .args(common_options(Some(&control_path)))
            .args([
                "-M",
                "-N",
                "-o",
                "ControlPersist=no",
                "-o",
                "ConnectTimeout=20",
            ])
            .arg("--")
            .arg(host)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        if let Some(server) = &server {
            command.envs(server.env());
        } else {
            command.args(["-o", "BatchMode=yes"]);
        }
        // A signal of the terminal that started this program is not meant for it: agents may go
        // on over it.
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        info!(host, "Connecting over SSH");
        let mut master = command.spawn()?;
        let stderr = spawn_stderr_reader(&mut master);
        let started = Instant::now();
        loop {
            let aborted = *abort.0.lock().unwrap_or_else(PoisonError::into_inner);
            if cancel.load(Ordering::Acquire) || aborted {
                let _ = master.kill();
                let _ = master.wait();
                return Err(SshError::Cancelled);
            }
            if let Some(status) = master.try_wait()? {
                let text = stderr.and_then(|t| t.join().ok()).unwrap_or_default();
                debug!(host, ?status, "SSH master exited during login");
                return Err(SshError::ConnectFailed {
                    host: host.to_owned(),
                    detail: ssh_error_summary(&text),
                });
            }
            if control::check(&control_path, host) {
                break;
            }
            if started.elapsed() > CONNECT_TIMEOUT {
                let _ = master.kill();
                let _ = master.wait();
                return Err(SshError::ConnectFailed {
                    host: host.to_owned(),
                    detail: "timed out while logging in".to_owned(),
                });
            }
            let guard = abort.0.lock().unwrap_or_else(PoisonError::into_inner);
            drop(abort.1.wait_timeout_while(guard, READY_POLL, |flag| !*flag));
        }
        drop(server);
        // The reader ends with the master; it only matters during the login.
        drop(stderr);

        let connection = Self::new(host, Some(control_path), Some(master));
        let login_shell = connection.login_shell()?;
        Self::finish_login(connection, login_shell)
    }

    /// A connection that is not registered yet.
    fn new(host: &str, control_path: Option<PathBuf>, master: Option<Child>) -> Self {
        Self {
            host: host.to_owned(),
            control_path,
            shell: LoginShell::Posix,
            info: Mutex::new(HostInfo::default()),
            master: Mutex::new(master),
            closed: AtomicBool::new(false),
            owner: shared::Owner::default(),
            unreachable: AtomicBool::new(false),
            permits: Permits::default(),
            #[cfg(windows)]
            prompts: Mutex::new(None),
        }
    }

    /// Checks the login shell, gathers host facts, and registers the logged-in connection.
    fn finish_login(mut connection: Self, login_shell: String) -> Result<Arc<Self>, SshError> {
        let host = connection.host.clone();
        let host = host.as_str();
        connection.shell = LoginShell::from_shell_path(&login_shell);
        if connection.shell == LoginShell::Csh {
            connection.close();
            return Err(SshError::UnsupportedShell {
                host: host.to_owned(),
                shell: login_shell,
            });
        }
        let mut info = HostInfo {
            login_shell,
            ..HostInfo::default()
        };
        match control::ssh_command().args(["-G", "--", host]).output() {
            Ok(output) => {
                host_info::apply_ssh_g(&mut info, &String::from_utf8_lossy(&output.stdout));
            }
            Err(err) => warn!(host, %err, "Could not read the SSH settings of the host"),
        }
        let probe = connection.run(
            &host_info::probe_script(helper::HELPER_PATH, helper::HELPER_VERSION_LINE),
            None,
        )?;
        host_info::apply_probe(&mut info, &String::from_utf8_lossy(&probe.stdout));
        info!(host, identity = %info.identity(), os = %info.os, "Connected over SSH");
        *connection
            .info
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = info;
        let connection = Arc::new(connection);
        registry::insert(Arc::clone(&connection));
        Ok(connection)
    }

    /// Asks the login shell for its own path; the one command sent without `sh -c`.
    #[cfg(unix)]
    fn login_shell(&self) -> Result<String, SshError> {
        let mut command = self.ssh_base(false);
        command.arg("echo $SHELL");
        let output = run_command(&mut command, None)?;
        if let Some(err) = self.transport_error(&output) {
            return Err(err);
        }
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
    }

    /// `ssh` with the control socket and the host, ready for the remote command line.
    fn ssh_base(&self, tty: bool) -> Command {
        let mut command = control::ssh_command();
        command.args(common_options(self.control_path.as_deref()));
        if self.control_path.is_some() {
            command.args(["-o", "ControlMaster=no"]);
        }
        #[cfg(windows)]
        self.prompt_options(&mut command, tty);
        #[cfg(unix)]
        command.args(["-o", "BatchMode=yes"]);
        command
            .arg(if tty { "-tt" } else { "-T" })
            .arg("--")
            .arg(&self.host);
        command
    }

    /// The remote command line that runs `script` with `sh`.
    fn remote_line(&self, script: &str) -> String {
        format!("sh -c {}", self.shell.quote(script))
    }

    /// The SSH destination.
    pub fn host_name(&self) -> &str {
        &self.host
    }

    /// Facts about the host gathered at login.
    pub fn info(&self) -> HostInfo {
        self.info
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Records that the watcher helper is now installed.
    pub fn mark_helper_installed(&self) {
        self.info
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .helper_installed = true;
    }

    /// Program and arguments that run `script` on the host inside a terminal (`ssh -tt`).
    pub fn pty_command(&self, script: &str) -> (String, Vec<OsString>) {
        let command = self.ssh_base(true);
        let mut args: Vec<OsString> = command.get_args().map(ToOwned::to_owned).collect();
        args.push(OsString::from(self.remote_line(script)));
        ("ssh".to_owned(), args)
    }

    /// Script that changes to the absolute remote folder `dir` and runs `then`.
    pub fn in_dir(dir: &str, then: &str) -> String {
        format!("cd -- {} || exit 1\n{then}", sh_quote(dir))
    }

    /// Waits for a free short-command slot and holds it until the permit is dropped.
    pub fn session_permit(self: &Arc<Self>) -> SessionPermit {
        self.permits.take();
        SessionPermit {
            connection: Arc::clone(self),
        }
    }

    /// Whether the master process still runs. Without a master (Windows) the connection lives
    /// until it is closed; a command that cannot log in reports that itself.
    pub fn is_alive(&self) -> bool {
        if self.closed.load(Ordering::Acquire) {
            return false;
        }
        let mut master = self.master.lock().unwrap_or_else(PoisonError::into_inner);
        match master.as_mut().map(Child::try_wait) {
            Some(Ok(None)) => true,
            Some(Ok(Some(_)) | Err(_)) => false,
            // The program that owns the master removes the socket when it closes it.
            None if self.is_shared() => self.control_path.as_ref().is_none_or(|path| path.exists()),
            None => self.control_path.is_none(),
        }
    }

    /// Whether the host answers, for the connection status. With a master this is
    /// [`Self::is_alive`]; without one (Windows) the last finished command decides, and the next
    /// one that gets through makes the connection reachable again.
    pub fn is_reachable(&self) -> bool {
        self.is_alive() && !self.unreachable.load(Ordering::Acquire)
    }

    /// Records whether a finished command got through; `ssh` itself fails with 255.
    fn note_exit(&self, status: Option<i32>) {
        if self.control_path.is_none()
            && let Some(status) = status
        {
            self.unreachable.store(status == 255, Ordering::Release);
        }
    }

    /// Ends the connection: stops the master, which ends every command still running over it.
    pub fn close(&self) {
        if self.closed.swap(true, Ordering::AcqRel) {
            return;
        }
        if self.is_shared() {
            registry::remove_if_same(&self.host, self);
            return;
        }
        if let Some(control_path) = &self.control_path {
            end_master(control_path, &self.host);
        }
        let master = self
            .master
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(mut master) = master {
            let _ = master.kill();
            let _ = master.wait();
        }
        if let Some(control_path) = &self.control_path {
            let _ = std::fs::remove_file(control_path);
        }
        #[cfg(windows)]
        drop(
            self.prompts
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .take(),
        );
        registry::remove_if_same(&self.host, self);
        info!(host = %self.host, "Disconnected SSH host");
    }
}

/// Asks the master process at `control_path` to end.
fn end_master(control_path: &Path, host: &str) {
    let _ = control::ssh_command()
        .args(common_options(Some(control_path)))
        .args(["-O", "exit", "--", host])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

impl Drop for Connection {
    fn drop(&mut self) {
        if !self.closed.load(Ordering::Acquire) {
            warn!(host = %self.host, "SSH connection dropped without closing it");
            self.close();
        }
    }
}

impl Runner for Connection {
    fn host(&self) -> &str {
        &self.host
    }

    fn command(&self, script: &str) -> Result<Command, SshError> {
        if !self.is_alive() {
            return Err(SshError::NotConnected {
                host: self.host.clone(),
            });
        }
        let mut command = self.ssh_base(false);
        command.arg(self.remote_line(script));
        Ok(command)
    }

    fn transport_error(&self, output: &RunOutput) -> Option<SshError> {
        self.note_exit(output.status);
        (output.status == Some(255)).then(|| {
            let detail = ssh_error_summary(&String::from_utf8_lossy(&output.stderr));
            if self.is_alive() {
                SshError::Disconnected {
                    host: self.host.clone(),
                    detail,
                }
            } else {
                SshError::NotConnected {
                    host: self.host.clone(),
                }
            }
        })
    }

    fn run(&self, script: &str, stdin: Option<&[u8]>) -> Result<RunOutput, SshError> {
        let _permit = self.permits.acquire();
        let mut command = self.command(script)?;
        let output = run_command(&mut command, stdin)?;
        self.transport_error(&output).map_or(Ok(output), Err)
    }
}

#[cfg(test)]
mod tests {
    use std::thread;

    use super::*;

    #[test]
    fn summarizes_ssh_errors() {
        assert_eq!(
            ssh_error_summary(
                "Warning: Permanently added 'x'.\nme@x: Permission denied (publickey).\n"
            ),
            "me@x: Permission denied (publickey)."
        );
        assert_eq!(ssh_error_summary(""), "ssh exited without a message");
    }

    #[test]
    fn rejects_invalid_hosts_without_starting_ssh() {
        let cancel = AtomicBool::new(false);
        let err = Connection::connect("-oProxyCommand=evil", None, &cancel);
        assert!(matches!(err, Err(SshError::ConnectFailed { .. })));
    }

    #[test]
    fn permits_limit_concurrency() {
        let permits = Arc::new(Permits::default());
        let guards: Vec<_> = (0..MAX_CONCURRENT_COMMANDS)
            .map(|_| permits.acquire())
            .collect();
        let waiting = Arc::clone(&permits);
        let (tx, rx) = std::sync::mpsc::channel();
        let thread = thread::spawn(move || {
            let _guard = waiting.acquire();
            let _ = tx.send(());
        });
        assert!(rx.recv_timeout(Duration::from_millis(100)).is_err());
        drop(guards);
        assert!(rx.recv_timeout(Duration::from_secs(60)).is_ok());
        let _ = thread.join();
    }

    #[test]
    fn without_a_master_the_last_command_decides_whether_the_host_is_reachable() {
        let finished = |status| RunOutput {
            status,
            ..RunOutput::default()
        };
        let connection = Connection::new("fixture", None, None);
        assert!(connection.is_reachable());
        assert!(connection.transport_error(&finished(Some(255))).is_some());
        assert!(!connection.is_reachable());
        assert!(connection.is_alive(), "later commands still try to log in");
        // A killed command says nothing about the host.
        assert!(connection.transport_error(&finished(None)).is_none());
        assert!(!connection.is_reachable());
        assert!(connection.transport_error(&finished(Some(1))).is_none());
        assert!(connection.is_reachable());
        connection.close();
        assert!(!connection.is_reachable());
    }

    #[test]
    fn commands_run_by_other_crates_report_how_they_ended() {
        let connection = Arc::new(Connection::new("fixture", None, None));
        let permit = connection.session_permit();
        permit.note_exit(Some(255));
        assert!(!connection.is_reachable());
        permit.note_exit(None);
        assert!(!connection.is_reachable());
        permit.note_exit(Some(128));
        assert!(connection.is_reachable());
        drop(permit);
        connection.close();
    }

    #[test]
    fn in_dir_quotes_the_folder() {
        assert_eq!(
            Connection::in_dir("/srv/my app", "git status"),
            "cd -- '/srv/my app' || exit 1\ngit status"
        );
    }
}
