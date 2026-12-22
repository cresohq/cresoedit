use super::*;
use crate::runner::LocalShell;
use std::error::Error;
use std::io::{BufRead, BufReader};
use std::process::Stdio;

#[test]
fn parses_watch_lines() {
    assert_eq!(parse_watch_line("ready\n"), Some(WatchLine::Ready));
    assert_eq!(parse_watch_line("tick"), Some(WatchLine::Tick));
    assert_eq!(
        parse_watch_line("."),
        Some(WatchLine::Changed(String::new()))
    );
    assert_eq!(
        parse_watch_line("./src/main.rs"),
        Some(WatchLine::Changed("src/main.rs".into()))
    );
    assert_eq!(
        parse_watch_line("./"),
        Some(WatchLine::Changed(String::new()))
    );
    assert_eq!(parse_watch_line(""), None);
}

#[test]
fn explanation_names_the_host_and_path() {
    let text = install_explanation("devbox");
    assert!(text.contains("devbox"));
    assert!(text.contains(HELPER_PATH));
}

/// Runs the helper script locally and checks that it reports a changed file.
#[test]
fn helper_reports_changed_files() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let script = dir.path().join("helper.sh");
    std::fs::write(&script, helper_script())?;
    let project = dir.path().join("project");
    std::fs::create_dir_all(project.join("node_modules"))?;
    let mut child = crate::runner::local_shell()
        .arg(&script)
        .arg("watch")
        .arg(&project)
        .arg("1")
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let stdout = child.stdout.take().ok_or("stdout")?;
    let mut lines = BufReader::new(stdout).lines();
    let first = lines.next().transpose()?;
    assert_eq!(first.as_deref(), Some("ready"));
    // mtimes have one-second resolution on some file systems.
    std::thread::sleep(std::time::Duration::from_millis(1100));
    std::fs::write(project.join("changed.txt"), "x")?;
    std::fs::write(project.join("node_modules/ignored.js"), "x")?;
    let mut changed = Vec::new();
    for line in lines.by_ref().take(12) {
        if let Some(WatchLine::Changed(path)) = parse_watch_line(&line?) {
            changed.push(path);
        }
        if changed.iter().any(|path| path == "changed.txt") {
            break;
        }
    }
    child.kill()?;
    child.wait()?;
    assert!(
        changed.iter().any(|path| path == "changed.txt"),
        "{changed:?}"
    );
    assert!(
        !changed.iter().any(|path| path.contains("ignored")),
        "{changed:?}"
    );
    Ok(())
}

#[test]
fn installs_into_home() -> Result<(), Box<dyn Error>> {
    let home = tempfile::tempdir()?;
    let runner = HomeShell(home.path().to_path_buf());
    install(&runner)?;
    let installed = std::fs::read_to_string(home.path().join(HELPER_PATH))?;
    assert!(installed.contains(HELPER_VERSION_LINE));
    Ok(())
}

/// A local shell with its own `$HOME`.
struct HomeShell(std::path::PathBuf);

impl Runner for HomeShell {
    fn host(&self) -> &'static str {
        "home"
    }

    fn command(&self, script: &str) -> Result<Command, SshError> {
        let mut command = LocalShell.command(script)?;
        command.env("HOME", &self.0);
        Ok(command)
    }
}
