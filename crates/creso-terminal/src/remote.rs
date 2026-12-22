//! Terminals of projects on an SSH host: the shell runs on the host (`ssh -tt`), in the
//! project folder, never on the local machine.

use std::fmt::Write as _;
use std::path::Path;

use creso_ssh::RemotePath;
use creso_ssh::quote::sh_quote;
use portable_pty::CommandBuilder;

use crate::error::TerminalError;

/// What the remote terminal runs.
#[derive(Debug, Clone, Copy)]
pub(crate) enum RemoteRun<'a> {
    /// The user's login shell, interactively.
    Shell,
    /// One command line through the user's shell (a task).
    Command(&'a str),
}

/// Whether `key` can be exported by a POSIX shell.
fn is_shell_identifier(key: &str) -> bool {
    let mut chars = key.chars();
    chars
        .next()
        .is_some_and(|first| first == '_' || first.is_ascii_alphabetic())
        && chars.all(|c| c == '_' || c.is_ascii_alphanumeric())
}

/// The script that prepares the folder and environment and starts the shell on the host.
pub(crate) fn remote_script(dir: &str, run: RemoteRun<'_>, env: &[(String, String)]) -> String {
    let mut script = format!("cd -- {} || exit 1\n", sh_quote(dir));
    for (key, value) in env.iter().filter(|(key, _)| is_shell_identifier(key)) {
        let _ = writeln!(script, "export {key}={}", sh_quote(value));
    }
    script.push_str("s=${SHELL:-/bin/sh}\n");
    match run {
        RemoteRun::Shell => script.push_str("exec \"$s\" -l"),
        RemoteRun::Command(command) => {
            let _ = write!(
                script,
                "set -- {}\ncase \"${{s##*/}}\" in\n  zsh|bash) exec \"$s\" -l -i -c \"$1\" ;;\n  fish) exec \"$s\" -l -c \"$1\" ;;\n  *) exec \"$s\" -c \"$1\" ;;\nesac",
                sh_quote(command)
            );
        }
    }
    script
}

/// The `ssh` command for a terminal in the remote folder `cwd`, or `None` for local folders.
///
/// # Errors
///
/// Returns [`TerminalError::SpawnShell`] when the host is not connected; the terminal then
/// does not start rather than opening a local shell.
pub(crate) fn command_for(
    cwd: Option<&Path>,
    run: RemoteRun<'_>,
    env: &[(String, String)],
) -> Result<Option<CommandBuilder>, TerminalError> {
    let Some(remote) = cwd.and_then(RemotePath::parse) else {
        return Ok(None);
    };
    let connection = creso_ssh::registry::get(remote.host()).ok_or_else(|| {
        TerminalError::SpawnShell(
            creso_ssh::SshError::NotConnected {
                host: remote.host().to_owned(),
            }
            .to_string(),
        )
    })?;
    let (program, args) = connection.pty_command(&remote_script(remote.path(), run, env));
    let mut command = CommandBuilder::new(program);
    command.args(args);
    Ok(Some(command))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scripts_change_folder_export_and_start_the_shell() {
        let env = vec![
            ("API_URL".to_owned(), "http://x/?a=b c".to_owned()),
            ("bad key".to_owned(), "x".to_owned()),
        ];
        let shell = remote_script("/srv/my app", RemoteRun::Shell, &env);
        assert!(shell.starts_with("cd -- '/srv/my app' || exit 1\n"));
        assert!(shell.contains("export API_URL='http://x/?a=b c'\n"));
        assert!(!shell.contains("bad key"));
        assert!(shell.ends_with("exec \"$s\" -l"));

        let task = remote_script(
            "/srv/app",
            RemoteRun::Command("cargo test && echo 'ok'"),
            &[],
        );
        assert!(task.contains("set -- 'cargo test && echo '\\''ok'\\'''"));
        assert!(task.contains("zsh|bash) exec \"$s\" -l -i -c \"$1\""));
    }

    #[cfg(unix)]
    #[test]
    fn task_scripts_run_in_a_posix_shell() -> Result<(), Box<dyn std::error::Error>> {
        let dir = std::env::temp_dir();
        let dir = dir.to_str().ok_or("utf-8")?;
        let script = remote_script(
            dir,
            RemoteRun::Command("printf %s \"$GREETING\""),
            &[("GREETING".to_owned(), "hi there".to_owned())],
        );
        let output = std::process::Command::new("/bin/sh")
            .arg("-c")
            .arg(script)
            .env("SHELL", "/bin/sh")
            .output()?;
        assert_eq!(String::from_utf8_lossy(&output.stdout), "hi there");
        Ok(())
    }

    #[test]
    fn local_folders_and_disconnected_hosts() {
        assert!(matches!(
            command_for(Some(Path::new("/tmp")), RemoteRun::Shell, &[]),
            Ok(None)
        ));
        let remote = creso_ssh::encode("never-connected.invalid", "/srv");
        let err = command_for(Some(&remote), RemoteRun::Shell, &[]);
        assert!(
            matches!(err, Err(TerminalError::SpawnShell(ref m)) if m.contains("not connected"))
        );
    }
}
