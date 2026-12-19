//! Coding agents for projects on an SSH host: the agent CLI runs on the host, in the remote
//! project folder, through the user's login shell there. Nothing falls back to a local agent.

use std::fmt::Write as _;
use std::path::Path;
use std::process::Command;

use creso_ssh::quote::sh_quote;
use creso_ssh::{RemotePath, Runner};

use crate::AgentError;
use crate::model::ALL_PROVIDERS;

/// The working folder as the agent sees it: the path on the host for remote projects.
pub(crate) fn protocol_cwd(cwd: &Path) -> String {
    RemotePath::parse(cwd).map_or_else(
        || cwd.display().to_string(),
        |remote| remote.path().to_owned(),
    )
}

/// Variables that only make sense on this machine: `PATH` and the folders of local account
/// profiles. The agent on the host uses its own login there.
fn is_local_only(key: &str) -> bool {
    key == "PATH"
        || ALL_PROVIDERS
            .iter()
            .any(|provider| provider.profile_env_var() == Some(key))
}

/// The script that starts `program` with `args` in `dir` on the host.
fn launch_script(dir: &str, program: &str, args: &[&str], env: &[(String, String)]) -> String {
    let mut script = format!("cd -- {} || exit 1\n", sh_quote(dir));
    for (key, value) in env.iter().filter(|(key, _)| !is_local_only(key)) {
        if key.chars().all(|c| c == '_' || c.is_ascii_alphanumeric()) && !key.is_empty() {
            let _ = writeln!(script, "export {key}={}", sh_quote(value));
        }
    }
    let mut command = vec![program];
    command.extend_from_slice(args);
    // A login shell sets up `PATH` (nvm, ~/.local/bin, …) the way a terminal on the host would.
    // fish has no `$0`/`$@`: it gets the command line in `$argv`.
    let _ = write!(
        script,
        "s=${{SHELL:-/bin/sh}}\nset -- {}\ncase \"${{s##*/}}\" in\n  fish) exec \"$s\" -l -c 'exec $argv' \"$@\" ;;\n  *) exec \"$s\" -lc 'exec \"$0\" \"$@\"' \"$@\" ;;\nesac",
        creso_ssh::quote::sh_join(&command)
    );
    script
}

/// The `ssh` command that starts the agent `binary` on the host of the remote `cwd`, or
/// `None` for a local `cwd`. The agent is found by its file name on the host's `PATH`.
pub(crate) fn agent_command(
    binary: &Path,
    args: &[&str],
    cwd: &Path,
    env: &[(String, String)],
) -> Option<Result<Command, AgentError>> {
    let remote = RemotePath::parse(cwd)?;
    let Some(program) = binary.file_name().and_then(|name| name.to_str()) else {
        return Some(Err(AgentError::Protocol(format!(
            "cannot start {} on {}",
            binary.display(),
            remote.host()
        ))));
    };
    let Some(connection) = creso_ssh::registry::get(remote.host()) else {
        return Some(Err(AgentError::Protocol(
            creso_ssh::SshError::NotConnected {
                host: remote.host().to_owned(),
            }
            .to_string(),
        )));
    };
    let script = launch_script(remote.path(), program, args, env);
    Some(
        connection
            .command(&script)
            .map_err(|err| AgentError::Protocol(err.to_string())),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remote_cwd_is_the_host_path() {
        let cwd = creso_ssh::encode("devbox", "/srv/app");
        assert_eq!(protocol_cwd(&cwd), "/srv/app");
        assert_eq!(protocol_cwd(Path::new("/tmp/x")), "/tmp/x");
    }

    #[test]
    fn launch_script_drops_local_only_variables() {
        let env = vec![
            (
                "CLAUDE_CONFIG_DIR".to_owned(),
                "/Users/me/profiles/a".to_owned(),
            ),
            ("PATH".to_owned(), "/opt/homebrew/bin".to_owned()),
            ("CRESO_SESSION".to_owned(), "it's 1".to_owned()),
        ];
        let script = launch_script("/srv/app", "codex", &["app-server"], &env);
        assert!(script.starts_with("cd -- '/srv/app' || exit 1\n"));
        assert!(!script.contains("profiles") && !script.contains("homebrew"));
        assert!(script.contains("export CRESO_SESSION='it'\\''s 1'"));
        assert!(script.contains("set -- 'codex' 'app-server'\n"));
        assert!(script.contains("fish) exec \"$s\" -l -c 'exec $argv' \"$@\""));
    }

    /// The script runs under a POSIX shell on the SSH host, which Windows does not have locally.
    #[cfg(unix)]
    #[test]
    fn launch_script_runs_the_program_in_the_folder() -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let real = dir.path().canonicalize()?;
        let script = launch_script(real.to_str().ok_or("utf-8")?, "pwd", &[], &[]);
        let output = Command::new("/bin/sh")
            .arg("-c")
            .arg(script)
            .env("SHELL", "/bin/sh")
            .output()?;
        assert_eq!(
            String::from_utf8_lossy(&output.stdout).trim(),
            real.to_string_lossy()
        );
        // With fish as login shell, where installed.
        if let Some(fish) = [
            "/opt/homebrew/bin/fish",
            "/usr/local/bin/fish",
            "/usr/bin/fish",
        ]
        .into_iter()
        .find(|path| Path::new(path).exists())
        {
            let output = Command::new("/bin/sh")
                .arg("-c")
                .arg(launch_script(
                    real.to_str().ok_or("utf-8")?,
                    "echo",
                    &["a b"],
                    &[],
                ))
                .env("SHELL", fish)
                .output()?;
            assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "a b");
        }
        Ok(())
    }

    #[test]
    fn local_folders_and_disconnected_hosts() {
        assert!(agent_command(Path::new("/usr/bin/codex"), &[], Path::new("/tmp"), &[]).is_none());
        let cwd = creso_ssh::encode("never-connected.invalid", "/srv");
        let result = agent_command(Path::new("/usr/bin/codex"), &[], &cwd, &[]);
        assert!(
            matches!(result, Some(Err(AgentError::Protocol(ref m))) if m.contains("not connected"))
        );
    }
}
