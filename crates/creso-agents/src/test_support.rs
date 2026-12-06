//! Helpers for tests that run scripts they wrote a moment ago.

use std::io::{self, Write as _};
use std::path::Path;
use std::process::{Command, Stdio};

/// Writes an executable script to `path` without opening it for writing in this process.
///
/// Linux refuses to run a file that any process still has open for writing (`ETXTBSY`). Tests
/// run in parallel and start processes: a child forked by another test while this one writes
/// its script holds the write handle until it execs, and running the script in that moment
/// fails. With `sh` as the writer, this process never has such a handle.
pub(crate) fn write_script(path: &Path, content: &str) -> io::Result<()> {
    let mut writer = Command::new("/bin/sh")
        .args(["-c", r#"cat > "$1" && chmod 755 "$1""#, "sh"])
        .arg(path)
        .stdin(Stdio::piped())
        .spawn()?;
    if let Some(mut stdin) = writer.stdin.take() {
        stdin.write_all(content.as_bytes())?;
    }
    if writer.wait()?.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "could not write {}",
            path.display()
        )))
    }
}
