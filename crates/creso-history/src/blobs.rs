//! Content-addressed, deflate-compressed storage of file contents.

use std::collections::HashSet;
use std::fs;
use std::io::{self, Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::time::Duration;

use flate2::Compression;
use flate2::read::DeflateDecoder;
use flate2::write::DeflateEncoder;
use sha2::{Digest as _, Sha256};

/// Stores every distinct content once under `objects/<2 hex>/<62 hex>`.
#[derive(Debug, Clone)]
pub(crate) struct BlobStore {
    objects: PathBuf,
}

impl BlobStore {
    pub(crate) fn new(dir: &Path) -> Self {
        Self {
            objects: dir.join("objects"),
        }
    }

    pub(crate) fn id_for(text: &str) -> String {
        hex::encode(Sha256::digest(text.as_bytes()))
    }

    pub(crate) fn path_for(&self, id: &str) -> io::Result<PathBuf> {
        let (prefix, rest) = id
            .split_at_checked(2)
            .filter(|(_, rest)| !rest.is_empty())
            .ok_or_else(|| io::Error::other("Invalid history object ID"))?;
        if !id.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(io::Error::other("Invalid history object ID"));
        }
        Ok(self.objects.join(prefix).join(rest))
    }

    /// Writes `text` unless an intact identical object already exists, returning its ID. An
    /// existing object that is damaged (for example truncated by a crash) is written again.
    pub(crate) fn put(&self, text: &str) -> io::Result<String> {
        let id = Self::id_for(text);
        let path = self.path_for(&id)?;
        if holds(&path, text.as_bytes()) {
            return Ok(id);
        }
        let parent = path
            .parent()
            .ok_or_else(|| io::Error::other("Invalid history object path"))?;
        fs::create_dir_all(parent)?;
        let temp = tempfile::NamedTempFile::new_in(parent)?;
        let mut encoder = DeflateEncoder::new(temp, Compression::fast());
        encoder.write_all(text.as_bytes())?;
        let temp = encoder.finish()?;
        temp.as_file().sync_all()?;
        temp.persist(&path).map_err(|err| err.error)?;
        Ok(id)
    }

    pub(crate) fn get(&self, id: &str) -> io::Result<String> {
        let file = fs::File::open(self.path_for(id)?)?;
        let mut text = String::new();
        DeflateDecoder::new(file).read_to_string(&mut text)?;
        Ok(text)
    }

    /// Compressed size of an object on disk (0 when missing).
    pub(crate) fn stored_size(&self, id: &str) -> u64 {
        self.path_for(id)
            .and_then(fs::metadata)
            .map_or(0, |meta| meta.len())
    }

    /// Deletes every object not in `keep` that is at least `min_age` old. Returns the number of
    /// removed objects.
    pub(crate) fn retain(&self, keep: &HashSet<&str>, min_age: Duration) -> io::Result<usize> {
        let mut removed = 0;
        let Ok(prefixes) = fs::read_dir(&self.objects) else {
            return Ok(0);
        };
        for prefix in prefixes.flatten() {
            let prefix_name = prefix.file_name().to_string_lossy().into_owned();
            let Ok(objects) = fs::read_dir(prefix.path()) else {
                continue;
            };
            for object in objects.flatten() {
                let id = format!("{prefix_name}{}", object.file_name().to_string_lossy());
                if !keep.contains(id.as_str()) && is_older_than(&object, min_age) {
                    fs::remove_file(object.path())?;
                    removed += 1;
                }
            }
            // Ignore failures: the directory still holds kept objects.
            let _ = fs::remove_dir(prefix.path());
        }
        Ok(removed)
    }
}

/// Whether the object at `path` decodes to exactly `expected`. Compares while decoding, so an
/// intact object costs no allocation of its full text.
fn holds(path: &Path, expected: &[u8]) -> bool {
    let Ok(file) = fs::File::open(path) else {
        return false;
    };
    let mut decoder = DeflateDecoder::new(io::BufReader::new(file));
    let mut rest = expected;
    let mut buf = [0_u8; 8 * 1024];
    loop {
        match decoder.read(&mut buf) {
            Ok(0) => return rest.is_empty(),
            Ok(read) => {
                let Some(chunk) = buf.get(..read) else {
                    return false;
                };
                match rest.strip_prefix(chunk) {
                    Some(remaining) => rest = remaining,
                    None => return false,
                }
            }
            Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
            Err(_) => return false,
        }
    }
}

/// Whether `entry` was written at least `min_age` ago (always true for a zero `min_age`).
fn is_older_than(entry: &fs::DirEntry, min_age: Duration) -> bool {
    min_age.is_zero()
        || entry
            .metadata()
            .and_then(|meta| meta.modified())
            .ok()
            .and_then(|modified| modified.elapsed().ok())
            .is_some_and(|age| age >= min_age)
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::fs;
    use std::io;
    use std::time::Duration;

    use super::BlobStore;

    #[test]
    fn stores_each_content_once_and_garbage_collects() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let blobs = BlobStore::new(dir.path());
        let first = blobs.put("hello\n")?;
        assert_eq!(blobs.put("hello\n")?, first);
        let second = blobs.put("")?;
        assert_eq!(blobs.get(&first)?, "hello\n");
        assert_eq!(blobs.get(&second)?, "");
        assert!(blobs.stored_size(&first) > 0);

        let keep = HashSet::from([first.as_str()]);
        assert_eq!(blobs.retain(&keep, Duration::from_hours(1))?, 0, "too new");
        assert_eq!(blobs.retain(&keep, Duration::ZERO)?, 1);
        assert!(blobs.get(&second).is_err());
        assert_eq!(blobs.get(&first)?, "hello\n");
        assert!(blobs.get("../../etc/passwd").is_err());
        Ok(())
    }

    #[test]
    fn rewrites_a_damaged_object_when_the_content_is_stored_again() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let blobs = BlobStore::new(dir.path());
        let text = "fn main() {}\n".repeat(200);
        let id = blobs.put(&text)?;
        let path = blobs.path_for(&id)?;
        let stored = fs::read(&path)?;

        // Truncated, empty, and garbage objects are all replaced.
        let damaged: [&[u8]; 3] = [
            stored.get(..stored.len() / 2).unwrap_or_default(),
            b"",
            b"x",
        ];
        for bytes in damaged {
            fs::write(&path, bytes)?;
            assert_ne!(blobs.get(&id).ok().as_deref(), Some(text.as_str()));
            assert_eq!(blobs.put(&text)?, id);
            assert_eq!(blobs.get(&id)?, text);
        }

        // An intact object is left alone.
        let modified = fs::metadata(&path)?.modified()?;
        std::thread::sleep(Duration::from_millis(20));
        blobs.put(&text)?;
        assert_eq!(fs::metadata(&path)?.modified()?, modified);
        Ok(())
    }
}
