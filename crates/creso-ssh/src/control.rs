//! Control sockets of the SSH master processes (Unix; OpenSSH for Windows cannot multiplex).

#[cfg(unix)]
use std::io;
#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
#[cfg(unix)]
use std::path::Path;
#[cfg(any(unix, test))]
use std::path::PathBuf;
use std::process::Command;
#[cfg(unix)]
use std::process::Stdio;
#[cfg(unix)]
use std::sync::OnceLock;

/// Environment variable naming an OpenSSH client configuration that replaces
/// `~/.ssh/config` for every `ssh` CresoEdit starts (tests and demo setups).
pub const CONFIG_ENV: &str = "CRESO_SSH_CONFIG";

#[cfg(test)]
thread_local! {
    /// A configuration for the `ssh` commands of this test thread, in place of [`CONFIG_ENV`].
    pub(crate) static TEST_CONFIG: std::cell::RefCell<Option<PathBuf>> =
        const { std::cell::RefCell::new(None) };
}

/// Starts `command` without a console window of its own on Windows: the Windows package's app
/// has no console, and `ssh` asks through [`crate::askpass`] (or not at all with
/// `BatchMode=yes`), never on a console.
#[cfg(windows)]
pub(crate) fn hide_console(command: &mut Command) {
    std::os::windows::process::CommandExt::creation_flags(command, 0x0800_0000); // CREATE_NO_WINDOW
}

/// A new `ssh` command, reading the configuration from [`CONFIG_ENV`] when it is set.
pub(crate) fn ssh_command() -> Command {
    let mut command = Command::new("ssh");
    #[cfg(windows)]
    hide_console(&mut command);
    #[cfg(test)]
    if let Some(config) = TEST_CONFIG.with_borrow(Clone::clone) {
        command.arg("-F").arg(config);
        return command;
    }
    if let Some(config) = std::env::var_os(CONFIG_ENV) {
        command.arg("-F").arg(config);
    }
    command
}

/// Finds the folder for a name, see [`place_sockets_with`].
#[cfg(unix)]
static SOCKET_DIR: OnceLock<fn(&str) -> PathBuf> = OnceLock::new();

/// Sets how the folder of the control and prompt sockets is found, given its name.
///
/// The app passes `creso_core::paths::socket_dir` before the first connection: this crate is below
/// `creso-core`, which decides where the app keeps its files. Only tests go without it:
/// their folder in `/tmp` is not one the app uses.
#[cfg(unix)]
pub fn place_sockets_with(socket_dir: fn(&str) -> PathBuf) {
    if SOCKET_DIR.set(socket_dir).is_err() {
        tracing::debug!("The folder of the SSH sockets is already set");
    }
}

/// The private folder that holds control and prompt sockets.
///
/// Its place comes from [`place_sockets_with`]. It belongs to the current user and nobody else may
/// read it.
///
/// # Errors
///
/// Returns an I/O error when the folder cannot be created or belongs to another user.
#[cfg(unix)]
pub(crate) fn control_dir() -> io::Result<PathBuf> {
    let user = std::env::var("USER").unwrap_or_else(|_| "user".to_owned());
    let name = format!("creso-ssh-{}", sanitize(&user));
    let dir = SOCKET_DIR.get().map_or_else(
        || PathBuf::from("/tmp").join(format!("{name}-test")),
        |socket_dir| socket_dir(&name),
    );
    match std::fs::DirBuilder::new().mode(0o700).create(&dir) {
        Ok(()) => {}
        Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {}
        Err(err) => return Err(err),
    }
    let meta = std::fs::symlink_metadata(&dir)?;
    let home_uid = dirs::home_dir()
        .and_then(|home| std::fs::metadata(home).ok())
        .map(|home| home.uid());
    if !meta.is_dir() || home_uid.is_some_and(|uid| uid != meta.uid()) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("{} is not a private folder of this user", dir.display()),
        ));
    }
    if meta.permissions().mode() & 0o077 != 0 {
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(dir)
}

#[cfg(unix)]
fn sanitize(name: &str) -> String {
    name.chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect()
}

/// The control socket of connection number `generation` to `host` inside `dir`: a short hash
/// of the destination plus the process and generation, so closing an old connection never
/// touches the socket of a newer one to the same host.
#[cfg(unix)]
pub(crate) fn control_path(dir: &Path, host: &str, generation: u64) -> PathBuf {
    dir.join(format!(
        "{:016x}-{}-{generation}",
        fnv1a(host.as_bytes()),
        std::process::id()
    ))
}

/// FNV-1a 64-bit hash.
#[cfg(unix)]
fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

/// Whether a master process answers on `control_path`.
#[cfg(unix)]
pub(crate) fn check(control_path: &Path, host: &str) -> bool {
    let mut control = std::ffi::OsString::from("ControlPath=");
    control.push(control_path);
    ssh_command()
        .arg("-o")
        .arg(control)
        .args(["-O", "check", "--", host])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn control_paths_are_short_and_distinct() -> io::Result<()> {
        let dir = control_dir()?;
        let a = control_path(&dir, "devbox", 0);
        let b = control_path(&dir, "me@devbox", 0);
        assert_ne!(a, b);
        assert_ne!(a, control_path(&dir, "devbox", 1));
        assert!(a.as_os_str().len() < 90, "{}", a.display());
        let mode = std::fs::metadata(&dir)?.permissions().mode();
        assert_eq!(mode & 0o077, 0);
        assert_eq!(sanitize("a.b/c"), "a_b_c");
        Ok(())
    }
}
