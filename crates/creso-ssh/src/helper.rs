//! The watcher helper: a small `sh` script CresoEdit installs on a host (after asking) to
//! report files changed outside the editor.
//!
//! Without it, remote projects still open, edit, save, search, and run Git, terminals, and
//! agents; only outside changes are not picked up until the file tree is refreshed.

use std::process::Command;

use crate::error::SshError;
use crate::fs::{SAVE_TEMP_MARKER, SKIPPED_DIRS};
use crate::quote::sh_quote;
use crate::runner::Runner;

/// Where the helper lives on the host, relative to the user's home folder.
pub const HELPER_PATH: &str = ".cache/cresoedit/remote-helper.sh";

/// Line that identifies the installed helper version.
pub const HELPER_VERSION_LINE: &str = "# creso-remote-helper v1";

/// Seconds between two scans of the watched project.
pub const WATCH_INTERVAL_SECS: u32 = 2;

/// The helper script as installed on the host.
pub fn helper_script() -> String {
    let prune = SKIPPED_DIRS
        .iter()
        .map(|name| format!("-name {}", sh_quote(name)))
        .collect::<Vec<_>>()
        .join(" -o ");
    format!(
        r#"#!/bin/sh
{version}
# Installed by CresoEdit. Prints the files that changed below a project folder, so open tabs
# and the file tree stay current while you work over SSH. Nothing runs unless CresoEdit starts
# it, and it stops when CresoEdit disconnects. You can delete this file at any time.
case "${{1:-}}" in
watch)
  cd -- "$2" || exit 1
  interval=${{3:-2}}
  m=$(mktemp "${{TMPDIR:-/tmp}}/creso-watch.XXXXXX") || exit 1
  trap 'rm -f -- "$m" "$m.next"' EXIT
  trap 'exit 0' HUP INT TERM PIPE
  echo ready || exit 0
  while :; do
    sleep "$interval"
    : > "$m.next"
    find . \( {prune} \) -prune -o -newer "$m" -print 2>/dev/null | grep -vF {marker}
    if [ -d .git ]; then
      find .git -maxdepth 1 \( -name HEAD -o -name index -o -name ORIG_HEAD -o -name MERGE_HEAD \) -newer "$m" -print 2>/dev/null
    fi
    mv -f -- "$m.next" "$m"
    echo tick || exit 0
  done
  ;;
version) echo v1 ;;
*) echo "usage: $0 watch <folder> [seconds]" >&2; exit 2 ;;
esac
"#,
        version = HELPER_VERSION_LINE,
        prune = prune,
        marker = sh_quote(SAVE_TEMP_MARKER),
    )
}

/// What the approval dialog says before CresoEdit installs the helper on `host`.
pub fn install_explanation(host: &str) -> String {
    format!(
        "CresoEdit can install a small helper script on {host} at ~/{HELPER_PATH} ({size} bytes, \
         plain sh, readable). It watches the open project for files changed outside CresoEdit, \
         so open tabs and the file tree stay current. It only runs while CresoEdit is connected \
         and installs nothing else. Without it, remote editing still works, but outside changes \
         only show up when you refresh the file tree.",
        size = helper_script().len()
    )
}

/// Installs (or updates) the helper on the host.
///
/// # Errors
///
/// Returns [`SshError::Remote`] when the host refuses the write, or a connection error.
pub fn install(runner: &dyn Runner) -> Result<(), SshError> {
    let script = format!(
        r#"f="$HOME"/{path}; mkdir -p -- "$(dirname -- "$f")" || exit 1
cat > "$f.tmp" && chmod 755 "$f.tmp" && mv -f -- "$f.tmp" "$f""#,
        path = sh_quote(HELPER_PATH)
    );
    runner
        .run(&script, Some(helper_script().as_bytes()))?
        .into_success()
        .map(drop)
}

/// A command that starts the helper watching the absolute remote folder `root`.
///
/// It prints `ready` once, then one changed path per line (`find` output: `.` for the folder
/// itself, `./relative/path` below it) followed by a `tick` line after every scan.
///
/// # Errors
///
/// Returns [`SshError::NotConnected`] when the host is not connected.
pub fn watch_command(runner: &dyn Runner, root: &str) -> Result<Command, SshError> {
    let script = format!(
        r#"exec sh "$HOME"/{path} watch {root} {interval}"#,
        path = sh_quote(HELPER_PATH),
        root = sh_quote(root),
        interval = WATCH_INTERVAL_SECS,
    );
    runner.command(&script)
}

/// One line of the helper's watch output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WatchLine {
    /// The watcher started.
    Ready,
    /// A scan finished; the paths since the previous tick belong together.
    Tick,
    /// A path relative to the watched folder changed (`""` for the folder itself).
    Changed(String),
}

/// Parses one line of the helper's watch output.
pub fn parse_watch_line(line: &str) -> Option<WatchLine> {
    let line = line.trim_end_matches(['\r', '\n']);
    match line {
        "" => None,
        "ready" => Some(WatchLine::Ready),
        "tick" => Some(WatchLine::Tick),
        "." => Some(WatchLine::Changed(String::new())),
        path => {
            let relative = path.strip_prefix("./").unwrap_or(path);
            Some(WatchLine::Changed(relative.to_owned()))
        }
    }
}

#[cfg(test)]
mod tests;
