//! Writing so that a crash or a full disk leaves either the old or the new version.

use std::fs::{self, File};
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};

use serde::Serialize;
use tempfile::NamedTempFile;

use super::ChatFiles;
use super::error::{At as _, ChatFileProblem, ChatFilesError, ProblemKind};

/// Most files flushed at the same time. The disk writes them together, which takes hardly longer
/// than one.
const FLUSHED_TOGETHER: usize = 16;

/// A finished file under a temporary name.
pub(super) struct Prepared {
    temp: NamedTempFile,
    path: PathBuf,
}

/// Files that are put in their place in groups. What is still waiting when this is dropped was
/// never written.
#[derive(Default)]
pub(super) struct Batch(Vec<Prepared>);

impl Batch {
    /// Adds a file, and puts all waiting ones in their place when there are enough. Their folder
    /// has to be flushed afterwards ([`sync_dir`]).
    pub(super) fn push(&mut self, file: Prepared) -> Result<(), ChatFilesError> {
        self.0.push(file);
        if self.0.len() < FLUSHED_TOGETHER {
            return Ok(());
        }
        self.finish()
    }

    pub(super) fn finish(&mut self) -> Result<(), ChatFilesError> {
        std::thread::scope(|scope| {
            let threads: Vec<_> = self
                .0
                .iter()
                .map(|file| scope.spawn(|| file.temp.as_file().sync_all().at(&file.path)))
                .collect();
            for (thread, file) in threads.into_iter().zip(&self.0) {
                let stopped = |_| Err(io::Error::other("the flush stopped")).at(&file.path);
                thread.join().unwrap_or_else(stopped)?;
            }
            Ok::<(), ChatFilesError>(())
        })?;
        for Prepared { temp, path } in self.0.drain(..) {
            creso_core::sharing::persist(temp, &path).at(&path)?;
        }
        Ok(())
    }
}

impl ChatFiles {
    pub(super) fn write_json(
        &self,
        path: &Path,
        value: &impl Serialize,
    ) -> Result<(), ChatFilesError> {
        let bytes = serde_json::to_vec(value)?;
        self.write(path, |file| file.write_all(&bytes))
    }

    /// Replaces `path` with what `fill` writes. On an error the previous version stays.
    pub(super) fn write(
        &self,
        path: &Path,
        fill: impl FnOnce(&mut File) -> io::Result<()>,
    ) -> Result<(), ChatFilesError> {
        let Prepared { temp, .. } = self.prepare(path, fill)?;
        temp.as_file().sync_all().at(path)?;
        creso_core::sharing::persist(temp, path).at(path)?;
        let folder = creso_core::sharing::parent_dir(path);
        sync_dir(folder).at(folder)
    }

    /// Writes what belongs at `path` under a temporary name.
    pub(super) fn prepare(
        &self,
        path: &Path,
        fill: impl FnOnce(&mut File) -> io::Result<()>,
    ) -> Result<Prepared, ChatFilesError> {
        let folder = creso_core::sharing::parent_dir(path);
        create_private_dir(folder).at(folder)?;
        // On Unix only the user can read it.
        let mut temp = NamedTempFile::new_in(self.tmp_dir()).at(path)?;
        fill(temp.as_file_mut()).at(path)?;
        Ok(Prepared {
            temp,
            path: path.to_path_buf(),
        })
    }

    /// Moves a damaged file out of the way with its content, and notes it for
    /// [`ChatFiles::take_problems`]. When this fails, the file is still where it was and must not
    /// be written over.
    pub(super) fn set_aside(
        &mut self,
        path: &Path,
        chat_id: Option<&str>,
        reason: &str,
    ) -> Result<ChatFileProblem, ChatFilesError> {
        let folder = self.dir.join("damaged");
        create_private_dir(&folder).at(&folder)?;
        let parent = creso_core::sharing::parent_dir(path);
        let name = |path: &Path| {
            path.file_name()
                .map_or_default(|name| name.to_string_lossy().into_owned())
        };
        let kept = folder.join(format!(
            "{}-{}-{}",
            name(parent),
            creso_core::clock::unix_nanos(),
            name(path)
        ));
        // The old folder may still have this chat: look there again next time.
        let taken = parent.join(super::takeover::LEDGER);
        remove_file(&taken).at(&taken)?;
        creso_core::sharing::rename(path, &kept).at(path)?;
        sync_dir(&folder).at(&folder)?;
        sync_dir(parent).at(parent)?;
        self.plain.remove(path);
        tracing::warn!(path = %path.display(), kept = %kept.display(), reason, "Set a damaged chat file aside");
        let problem = ChatFileProblem {
            path: path.to_path_buf(),
            chat_id: chat_id.map(str::to_owned),
            kind: ProblemKind::SetAside(kept),
            detail: reason.to_owned(),
        };
        self.problems.push(problem.clone());
        Ok(problem)
    }

    /// Like [`Self::set_aside`], for a list that has to go on. A file that cannot be moved stays
    /// where it is and is only noted.
    pub(super) fn set_aside_or_note(&mut self, path: &Path, chat_id: Option<&str>, reason: &str) {
        if let Err(err) = self.set_aside(path, chat_id, reason) {
            self.problems.push(ChatFileProblem {
                path: path.to_path_buf(),
                chat_id: chat_id.map(str::to_owned),
                kind: ProblemKind::Unreadable,
                detail: format!("{reason}; it could not be set aside: {err}"),
            });
        }
    }
}

/// Creates `dir` with its parents, readable only by the user, and makes sure it lasts.
pub(super) fn create_private_dir(dir: &Path) -> io::Result<()> {
    if dir.is_dir() {
        return Ok(());
    }
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    let missing: Vec<PathBuf> = dir
        .ancestors()
        .take_while(|path| !path.as_os_str().is_empty() && !path.is_dir())
        .map(Path::to_path_buf)
        .collect();
    builder.create(dir)?;
    for created in missing {
        sync_dir(creso_core::sharing::parent_dir(&created))?;
    }
    Ok(())
}

/// Makes renames and removals in `dir` last. Windows does this with the rename itself.
#[cfg_attr(
    not(unix),
    expect(
        clippy::missing_const_for_fn,
        clippy::unnecessary_wraps,
        reason = "does nothing on Windows, and can fail elsewhere"
    )
)]
pub(super) fn sync_dir(dir: &Path) -> io::Result<()> {
    #[cfg(unix)]
    File::open(dir)?.sync_all()?;
    #[cfg(not(unix))]
    let _ = dir;
    Ok(())
}

/// Creates `dir`, or removes the files a crash left in it.
pub(super) fn empty_dir(dir: &Path) -> io::Result<()> {
    create_private_dir(dir)?;
    for entry in fs::read_dir(dir)? {
        remove_file(&entry?.path())?;
    }
    Ok(())
}

/// Removes a file that may be missing. Returns whether it was there.
pub(super) fn remove_file(path: &Path) -> io::Result<bool> {
    match creso_core::sharing::retry_transient(|| fs::remove_file(path)) {
        Ok(()) => Ok(true),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(false),
        Err(err) => Err(err),
    }
}

/// Reads a file that may be missing.
pub(super) fn read_optional(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err),
    }
}

/// What is in `dir`, which may be missing.
pub(super) fn entries(dir: &Path) -> Result<Vec<PathBuf>, ChatFilesError> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(err).at(dir),
    };
    entries.map(|entry| Ok(entry.at(dir)?.path())).collect()
}
