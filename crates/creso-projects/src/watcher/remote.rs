//! Watching a project on an SSH host through the installed helper (see
//! [`creso_ssh::helper`]). Its output becomes the same `notify` events the local watcher sends.

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::thread;

use notify::event::ModifyKind;
use notify::{Event, EventKind};
use tracing::{debug, warn};

use super::EventSink;
use crate::ProjectError;

/// The helper process watching one remote project; stopped when dropped.
pub(super) struct RemoteWatch {
    child: Child,
}

impl RemoteWatch {
    /// Starts the helper for the remote `root` and forwards its changes to `sink`.
    pub(super) fn start(root: &Path, sink: EventSink) -> Result<Self, ProjectError> {
        let unavailable = |reason: String| ProjectError::RemoteWatchUnavailable(reason);
        let (connection, remote) =
            creso_ssh::registry::resolve(root).map_err(|err| unavailable(err.to_string()))?;
        if !connection.info().helper_installed {
            return Err(unavailable(format!(
                "the CresoEdit helper is not installed on {}",
                remote.host()
            )));
        }
        let mut command = creso_ssh::helper::watch_command(connection.as_ref(), remote.path())
            .map_err(|err| unavailable(err.to_string()))?;
        let mut child = command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| unavailable("no output from the helper".to_owned()))?;
        let root = root.to_path_buf();
        thread::Builder::new()
            .name("creso-remote-watch".into())
            .spawn(move || forward(&root, BufReader::new(stdout), &sink))?;
        Ok(Self { child })
    }
}

impl Drop for RemoteWatch {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Turns helper output lines into watcher events until the helper stops.
fn forward(root: &Path, reader: impl BufRead, sink: &EventSink) {
    for line in reader.lines() {
        let Ok(line) = line else {
            break;
        };
        if let Some(path) = changed_path(root, &line) {
            sink(Ok(
                Event::new(EventKind::Modify(ModifyKind::Any)).add_path(path)
            ));
        }
    }
    // The connection dropped or the helper was stopped: everything may be stale now.
    debug!(root = %root.display(), "Remote watcher stopped");
    sink(Err(notify::Error::generic("the remote watcher stopped")));
}

/// The remote path a helper output line reports as changed, if any.
fn changed_path(root: &Path, line: &str) -> Option<PathBuf> {
    match creso_ssh::helper::parse_watch_line(line)? {
        creso_ssh::helper::WatchLine::Changed(relative) if relative.is_empty() => {
            Some(root.to_path_buf())
        }
        creso_ssh::helper::WatchLine::Changed(relative) => {
            if relative.split('/').any(|part| part == "..") {
                warn!(%relative, "Ignoring a remote change outside the project");
                return None;
            }
            Some(root.join(relative))
        }
        creso_ssh::helper::WatchLine::Ready | creso_ssh::helper::WatchLine::Tick => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    #[test]
    fn maps_helper_lines_to_remote_paths() {
        let root = creso_ssh::encode("devbox", "/srv/app");
        assert_eq!(
            changed_path(&root, "./src/main.rs"),
            Some(root.join("src/main.rs"))
        );
        assert_eq!(changed_path(&root, "."), Some(root.clone()));
        assert_eq!(changed_path(&root, "tick"), None);
        assert_eq!(changed_path(&root, "./../etc/passwd"), None);
    }

    #[test]
    fn forwards_changes_and_reports_the_end() {
        let root = creso_ssh::encode("devbox", "/srv/app");
        let events = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&events);
        let sink: EventSink = Arc::new(move |event| {
            if let Ok(mut events) = seen.lock() {
                events.push(
                    event
                        .map(|event| event.paths)
                        .map_err(|err| err.to_string()),
                );
            }
        });
        forward(&root, &b"ready\n./a.rs\ntick\n"[..], &sink);
        let events = events.lock().map_or_default(|events| events.clone());
        assert_eq!(events.len(), 2);
        assert_eq!(events.first(), Some(&Ok(vec![root.join("a.rs")])));
        assert!(matches!(events.get(1), Some(Err(_))));
    }

    #[test]
    fn a_disconnected_host_cannot_be_watched() {
        let root = creso_ssh::encode("never-connected.invalid", "/srv/app");
        let sink: EventSink = Arc::new(|_| {});
        assert!(matches!(
            RemoteWatch::start(&root, sink),
            Err(ProjectError::RemoteWatchUnavailable(_))
        ));
    }
}
