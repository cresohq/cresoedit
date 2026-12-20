//! Append-only JSON-lines log of versions, agent claims, and turn ends.

use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead as _, BufReader, Read as _, Seek as _, SeekFrom, Write as _};
use std::path::Path;

use serde::{Deserialize, Serialize};
use tracing::warn;

use crate::model::VersionSource;

/// One line of the history log. Short field names keep long-lived logs compact.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "k", rename_all = "snake_case")]
pub(crate) enum Record {
    /// A file version.
    Version {
        id: u64,
        /// Project-relative path with `/` separators.
        p: String,
        /// Observation time in Unix milliseconds.
        t: u64,
        /// Content object ID, `None` when the file did not exist.
        b: Option<String>,
        s: VersionSource,
        /// Whether the previous version was on disk right before this one.
        #[serde(default = "default_true")]
        c: bool,
    },
    /// An agent turn announced an edit to a file.
    Claim {
        chat: String,
        prompt: u64,
        label: String,
        /// Turn start in Unix milliseconds.
        start: u64,
        t: u64,
        p: String,
    },
    /// An agent turn finished.
    End { chat: String, prompt: u64, t: u64 },
}

const fn default_true() -> bool {
    true
}

/// Reads every well-formed record, skipping malformed lines such as a torn write after a crash.
pub(crate) fn load(path: &Path) -> io::Result<Vec<Record>> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(err),
    };
    let mut records = Vec::new();
    let mut reader = BufReader::new(file);
    let mut bytes = Vec::new();
    while reader.read_until(b'\n', &mut bytes)? != 0 {
        let line = std::str::from_utf8(&bytes);
        match line {
            Ok(line) if line.trim().is_empty() => {}
            Ok(line) => match serde_json::from_str(line) {
                Ok(record) => records.push(record),
                Err(err) => warn!(?err, "Skipping unreadable local history record"),
            },
            Err(err) => warn!(?err, "Skipping local history record with invalid UTF-8"),
        }
        bytes.clear();
    }
    Ok(records)
}

pub(crate) fn open_append(path: &Path) -> io::Result<File> {
    let mut file = OpenOptions::new()
        .create(true)
        .read(true)
        .append(true)
        .open(path)?;
    if let Some(last_offset) = file.metadata()?.len().checked_sub(1) {
        file.seek(SeekFrom::Start(last_offset))?;
        let mut last_byte = [0];
        file.read_exact(&mut last_byte)?;
        if last_byte != *b"\n" {
            // Separate future records from the existing line, including a partially written one.
            file.write_all(b"\n")?;
        }
    }
    Ok(file)
}

/// Appends a record with a single `write` so concurrent appenders never interleave lines.
pub(crate) fn append(file: &mut File, record: &Record) -> Result<(), serde_json::Error> {
    let mut line = serde_json::to_vec(record)?;
    line.push(b'\n');
    file.write_all(&line).map_err(serde_json::Error::io)
}

/// Atomically replaces the log with `records`.
pub(crate) fn rewrite(path: &Path, records: &[Record]) -> io::Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::other("Invalid history log path"))?;
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    for record in records {
        let mut line = serde_json::to_vec(record)?;
        line.push(b'\n');
        temp.write_all(&line)?;
    }
    temp.as_file().sync_all()?;
    temp.persist(path).map_err(|err| err.error)?;
    Ok(())
}

/// Ensures `dir` exists and is private to the current user.
pub(crate) fn ensure_private_dir(dir: &Path) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::io::{self, Write as _};

    use super::{Record, append, load, open_append, rewrite};
    use crate::model::VersionSource;

    #[test]
    fn round_trips_records_and_skips_torn_lines() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("log.jsonl");
        assert_eq!(load(&path)?, []);
        let version = Record::Version {
            id: 1,
            p: "src/a.rs".into(),
            t: 5,
            b: None,
            s: VersionSource::Disk,
            c: false,
        };
        let end = Record::End {
            chat: "chat".into(),
            prompt: 3,
            t: 9,
        };
        let mut file = open_append(&path)?;
        append(&mut file, &version)?;
        append(&mut file, &end)?;
        file.write_all(b"{\"k\":\"version\",\"id\":")?;
        assert_eq!(load(&path)?, vec![version.clone(), end]);

        drop(file); // Compaction closes the append handle before replacement.
        rewrite(&path, std::slice::from_ref(&version))?;
        assert_eq!(load(&path)?, vec![version]);
        Ok(())
    }

    #[test]
    fn recovers_existing_and_new_versions_around_a_torn_utf8_record() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("log.jsonl");
        let version = |id| Record::Version {
            id,
            p: "src/grüße.rs".into(),
            t: id,
            b: None,
            s: VersionSource::Disk,
            c: false,
        };
        let mut file = open_append(&path)?;
        append(&mut file, &version(1))?;
        file.write_all(b"{\"k\":\"version\",\"p\":\"gr\xc3")?;
        drop(file);

        assert_eq!(load(&path)?, [version(1)]);
        append(&mut open_append(&path)?, &version(2))?;
        assert_eq!(load(&path)?, [version(1), version(2)]);
        Ok(())
    }

    #[test]
    fn older_version_lines_default_to_continuous() -> Result<(), serde_json::Error> {
        let record: Record =
            serde_json::from_str(r#"{"k":"version","id":2,"p":"a","t":1,"b":"ab","s":"disk"}"#)?;
        assert!(matches!(record, Record::Version { c: true, .. }));
        Ok(())
    }
}
