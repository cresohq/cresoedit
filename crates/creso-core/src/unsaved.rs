//! Backups of unsaved buffers, so quitting, closing a window, or a crash never loses text.
//!
//! Every window writes the unsaved buffers of its project into its own *slot*: a folder in
//! [`UnsavedStore::default_location`] with one text file per buffer and a `tabs.toml` manifest
//! that names the project. The slot of a closed window (or of a project the window switched
//! away from) waits until that project opens again, which adopts it; buffers without a project
//! wait for the next window without one. Slots nobody adopts are removed after
//! [`MAX_SLOT_AGE`].
//!
//! Folders are created readable by the user only. Every write goes through a temporary file
//! and a rename, so a crash leaves either the previous or the new backup, never half of one.

mod folder_move;

use std::collections::{HashMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufWriter, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};
use tracing::warn;

use crate::{
    ALL_LANGUAGES, CoreError, Document, DocumentId, DocumentTextSnapshot, LanguageId, LineEnding,
    OpenEncoding, TextEncoding, app_data_dir,
};

/// Folder of the store inside [`app_data_dir`].
const STORE_DIR_NAME: &str = "unsaved";
/// Manifest of a slot: the project and every buffer's metadata.
const MANIFEST_NAME: &str = "tabs.toml";
/// Extension of a buffer's text file.
const TEXT_EXTENSION: &str = "txt";
/// Extension of a file that is being written.
const TEMP_EXTENSION: &str = "tmp";
/// Current manifest format.
const MANIFEST_VERSION: u32 = 1;
/// Longest accepted slot id or buffer key.
const MAX_NAME_LEN: usize = 64;

/// Slots that were not written for this long are removed by [`UnsavedStore::scan`].
pub const MAX_SLOT_AGE: Duration = Duration::from_hours(30 * 24);

/// Makes slot ids unique within one process even when the clock does not move.
static NEXT_SLOT: AtomicU64 = AtomicU64::new(0);

/// Name of a backup slot (its folder).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SlotId(String);

impl SlotId {
    /// A new id that no other slot uses.
    #[must_use]
    pub fn generate() -> Self {
        let nanos = crate::clock::unix_nanos();
        let sequence = NEXT_SLOT.fetch_add(1, Ordering::Relaxed);
        Self(format!("s{nanos:x}-{:x}-{sequence:x}", std::process::id()))
    }

    /// Accepts the folder name of a slot. Anything that could leave the store folder (or that
    /// another program put there) is rejected.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        (name.starts_with('s') && is_safe_name(name)).then(|| Self(name.to_owned()))
    }

    /// The folder name.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Whether `name` is a short, plain file name (`[a-z0-9-]`).
fn is_safe_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_NAME_LEN
        && name
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

/// One unsaved buffer to back up. Built in O(1) on the UI thread with [`Self::of`].
#[derive(Debug, Clone)]
pub struct BufferBackup {
    /// File name of the text inside the slot (`[a-z0-9-]`, unique within the slot).
    pub key: String,
    /// The file the buffer belongs to, or `None` for an untitled tab.
    pub path: Option<PathBuf>,
    /// Tab name of an untitled buffer.
    pub untitled_name: String,
    /// Stable language choice, including a pack still waiting for activation.
    language: String,
    /// Line endings the buffer saves with.
    pub line_ending: LineEnding,
    /// Encoding the buffer saves in.
    pub encoding: TextEncoding,
    /// The saved text the edits started from; tells later whether the file changed on disk.
    pub base: DocumentTextSnapshot,
    /// The unsaved text.
    pub text: DocumentTextSnapshot,
    /// Whether the text changed since this key was last written. `false` keeps the text file
    /// that is already in the slot.
    pub text_changed: bool,
    /// The file already changed on disk under the unsaved edits. Restoring keeps reporting it,
    /// even though `base` is the file's new text by then.
    pub changed_on_disk: bool,
}

impl BufferBackup {
    /// Backup of `doc` under `key`. O(1): only snapshots are taken.
    #[must_use]
    pub fn of(doc: &Document, key: String, text_changed: bool) -> Self {
        let path = doc.path().map(Path::to_path_buf);
        let untitled_name = if path.is_some() {
            String::new()
        } else {
            doc.display_name()
        };
        Self {
            key,
            path,
            untitled_name,
            language: doc.backup_language(),
            line_ending: doc.line_ending(),
            encoding: doc.encoding(),
            base: doc.saved_snapshot(),
            text: doc.text_snapshot(),
            text_changed,
            changed_on_disk: false,
        }
    }
}

/// A slot on disk and the project its buffers belong to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlotSummary {
    /// The slot.
    pub id: SlotId,
    /// Project root of the window that wrote it, or `None` for a window without a project.
    pub project: Option<PathBuf>,
}

/// A buffer read back from a slot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestoredBuffer {
    /// Saved pack key, including when startup has not yet registered the grammar.
    pack: Option<String>,
    auto_language: bool,
    /// The file the buffer belongs to, or `None` for an untitled tab.
    pub path: Option<PathBuf>,
    /// Tab name of an untitled buffer.
    pub untitled_name: String,
    /// Language of the buffer.
    pub language: LanguageId,
    /// Line endings the buffer saves with.
    pub line_ending: LineEnding,
    /// Encoding the buffer saves in, or `None` in a backup that does not name one.
    pub encoding: Option<TextEncoding>,
    /// Fingerprint of the saved text the edits started from (see
    /// [`DocumentTextSnapshot::fingerprint`]).
    pub base_fingerprint: Option<u64>,
    /// The file had already changed on disk when the backup was written.
    pub changed_on_disk: bool,
    /// The unsaved text (`\n` line endings).
    pub text: String,
}

/// A document rebuilt from a [`RestoredBuffer`].
#[derive(Debug)]
pub struct RestoredDocument {
    /// The document: the file as it is on disk now, with the unsaved text on top (so it is
    /// marked unsaved unless both are equal).
    pub document: Document,
    /// The file on disk is not the text the unsaved edits started from (or could not be read).
    pub changed_on_disk: bool,
}

impl RestoredBuffer {
    /// Rebuilds the document. Reads the file from disk: call it on a background thread.
    #[must_use]
    pub fn into_document(self, id: DocumentId) -> RestoredDocument {
        let Some(path) = self.path else {
            let mut document = Document::new_untitled_named(id, self.untitled_name, self.language);
            if let Some(key) = self.pack {
                document.restore_pack(key);
            }
            document.sync_content(&self.text);
            document.set_line_ending(self.line_ending);
            return RestoredDocument {
                document,
                changed_on_disk: false,
            };
        };
        // Detecting it again would read a file the user reopened in another encoding as different
        // text, and save it in the wrong one.
        let encoding = self
            .encoding
            .map_or(OpenEncoding::Detect, OpenEncoding::Prefer);
        let (mut document, readable) = match Document::from_file_with(id, path.clone(), encoding) {
            Ok(document) => (document, true),
            Err(CoreError::Io(err)) if err.kind() == ErrorKind::NotFound => {
                let mut document = Document::new_at_path(id, path);
                document.set_encoding(self.encoding.unwrap_or_default());
                (document, true)
            }
            Err(err) => {
                warn!(path = %path.display(), ?err, "Could not read the file of an unsaved backup");
                (Document::new_at_path(id, path), false)
            }
        };
        let on_disk = document.saved_snapshot().fingerprint();
        let changed_on_disk =
            self.changed_on_disk || !readable || self.base_fingerprint != Some(on_disk);
        document.sync_content(&self.text);
        document.set_line_ending(self.line_ending);
        // Before Fish was its own language, backups of fish files said Shell.
        if let Some(key) = self.pack {
            document.restore_pack(key);
        } else if !self.auto_language
            && (document.language() != LanguageId::Fish || self.language != LanguageId::Shell)
        {
            document.set_language(self.language);
        }
        RestoredDocument {
            document,
            changed_on_disk,
        }
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Manifest {
    version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    project: Option<PathBuf>,
    #[serde(default)]
    buffers: Vec<ManifestEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ManifestEntry {
    key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    path: Option<PathBuf>,
    #[serde(default)]
    name: String,
    #[serde(default)]
    language: String,
    #[serde(default)]
    crlf: bool,
    /// [`TextEncoding::label`]; missing in backups of CresoEdit 4.0.0 and older.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    encoding: Option<String>,
    /// Hex fingerprint of the base text (TOML integers stop at `i64::MAX`).
    #[serde(default)]
    base: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    changed_on_disk: bool,
}

impl ManifestEntry {
    fn restore(self, text: String) -> RestoredBuffer {
        let language = ALL_LANGUAGES
            .iter()
            .copied()
            .find(|language| language.display_name() == self.language)
            .unwrap_or_default();
        RestoredBuffer {
            pack: self.language.strip_prefix("pack:").map(str::to_owned),
            auto_language: self.language == "auto",
            path: self.path,
            untitled_name: self.name,
            language,
            line_ending: if self.crlf {
                LineEnding::Crlf
            } else {
                LineEnding::Lf
            },
            encoding: self.encoding.as_deref().and_then(TextEncoding::from_label),
            base_fingerprint: u64::from_str_radix(&self.base, 16).ok(),
            changed_on_disk: self.changed_on_disk,
            text,
        }
    }
}

/// The backup folder and its slots. Every method does blocking I/O.
#[derive(Debug, Clone)]
pub struct UnsavedStore {
    root: PathBuf,
}

impl UnsavedStore {
    /// A store in `root`.
    #[must_use]
    pub const fn new(root: PathBuf) -> Self {
        Self { root }
    }

    /// The store in CresoEdit's data folder ([`app_data_dir`]).
    #[must_use]
    pub fn default_location() -> Self {
        Self::new(app_data_dir().join(STORE_DIR_NAME))
    }

    /// The store folder.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    fn slot_dir(&self, slot: &SlotId) -> PathBuf {
        self.root.join(slot.as_str())
    }

    /// Lists the slots and removes those not written for `max_age`. Reads nothing else when
    /// the store folder does not exist.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Io`] if the store folder cannot be listed.
    pub fn scan(&self, max_age: Duration, now: SystemTime) -> Result<Vec<SlotSummary>, CoreError> {
        let entries = match fs::read_dir(&self.root) {
            Ok(entries) => entries,
            Err(err) if err.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
            Err(err) => return Err(err.into()),
        };
        let mut slots = Vec::new();
        for entry in entries.flatten() {
            let Some(id) = entry.file_name().to_str().and_then(SlotId::parse) else {
                continue;
            };
            let dir = entry.path();
            if !entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                continue;
            }
            let manifest_path = dir.join(MANIFEST_NAME);
            let written = fs::metadata(&manifest_path)
                .or_else(|_| fs::metadata(&dir))
                .and_then(|meta| meta.modified())
                .ok();
            let expired = written
                .and_then(|written| now.duration_since(written).ok())
                .is_some_and(|age| age > max_age);
            if expired {
                if let Err(err) = fs::remove_dir_all(&dir) {
                    warn!(
                        slot = id.as_str(),
                        ?err,
                        "Could not remove an old unsaved backup"
                    );
                }
                continue;
            }
            match read_manifest(&manifest_path) {
                Ok(Some(manifest)) => slots.push(SlotSummary {
                    id,
                    project: manifest.project,
                }),
                Ok(None) => {}
                Err(err) => warn!(slot = id.as_str(), ?err, "Unreadable unsaved backup"),
            }
        }
        slots.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(slots)
    }

    /// Makes `slot` hold exactly `buffers` of `project`. Text files of buffers whose text did
    /// not change are kept; files of buffers that are gone are removed. No buffers removes the
    /// slot.
    ///
    /// TOML only stores UTF-8 paths: buffers whose file path is not valid UTF-8 are left out,
    /// and a `project` that is not is written as no project, so every other buffer is still
    /// backed up.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError`] if a folder or file cannot be written.
    pub fn write_slot(
        &self,
        slot: &SlotId,
        project: Option<&Path>,
        buffers: &[BufferBackup],
    ) -> Result<(), CoreError> {
        if buffers.is_empty() {
            return self.remove_slot(slot);
        }
        let dir = self.slot_dir(slot);
        create_private_dir(&self.root)?;
        create_private_dir(&dir)?;
        let manifest_path = dir.join(MANIFEST_NAME);
        let previous: HashMap<String, String> = read_manifest(&manifest_path)
            .ok()
            .flatten()
            .map_or_else(HashMap::new, |manifest| {
                manifest
                    .buffers
                    .into_iter()
                    .map(|entry| (entry.key, entry.base))
                    .collect()
            });

        let mut entries = Vec::with_capacity(buffers.len());
        let mut keys = HashSet::with_capacity(buffers.len());
        for buffer in buffers {
            if buffer
                .path
                .as_deref()
                .is_some_and(|path| path.to_str().is_none())
            {
                // TOML only stores UTF-8 paths; one such buffer must not cost the others theirs.
                warn!(
                    key = buffer.key,
                    "Skipping an unsaved backup whose file path is not UTF-8"
                );
                continue;
            }
            if !is_safe_name(&buffer.key) || !keys.insert(buffer.key.as_str()) {
                warn!(
                    key = buffer.key,
                    "Skipping an unsaved backup with an invalid key"
                );
                continue;
            }
            let text_path = dir.join(format!("{}.{TEXT_EXTENSION}", buffer.key));
            let kept_base = (!buffer.text_changed && text_path.is_file())
                .then(|| previous.get(&buffer.key).cloned())
                .flatten();
            let base = if let Some(base) = kept_base {
                base
            } else {
                write_private(&text_path, |file| {
                    buffer
                        .text
                        .write_encoded(LineEnding::Lf, TextEncoding::Utf8, file)
                })?;
                format!("{:016x}", buffer.base.fingerprint())
            };
            entries.push(ManifestEntry {
                key: buffer.key.clone(),
                path: buffer.path.clone(),
                name: buffer.untitled_name.clone(),
                language: buffer.language.clone(),
                crlf: buffer.line_ending == LineEnding::Crlf,
                encoding: Some(buffer.encoding.label().to_owned()),
                base,
                changed_on_disk: buffer.changed_on_disk,
            });
        }
        if entries.is_empty() {
            return self.remove_slot(slot);
        }
        let project = project.filter(|path| {
            let utf8 = path.to_str().is_some();
            if !utf8 {
                // The buffers are still backed up; a window without a project restores them.
                warn!("Backing up unsaved tabs without their project: its path is not UTF-8");
            }
            utf8
        });
        let manifest = Manifest {
            version: MANIFEST_VERSION,
            project: project.map(Path::to_path_buf),
            buffers: entries,
        };
        let serialized = toml::to_string_pretty(&manifest)?;
        write_private(&manifest_path, |file| file.write_all(serialized.as_bytes()))?;
        remove_unlisted_files(&dir, &keys);
        Ok(())
    }

    /// Reads every buffer of `slot`. A buffer whose text file is missing is skipped.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError`] if the manifest cannot be read or parsed.
    pub fn read_slot(&self, slot: &SlotId) -> Result<Vec<RestoredBuffer>, CoreError> {
        let dir = self.slot_dir(slot);
        let Some(manifest) = read_manifest(&dir.join(MANIFEST_NAME))? else {
            return Ok(Vec::new());
        };
        let mut buffers = Vec::with_capacity(manifest.buffers.len());
        for entry in manifest.buffers {
            if !is_safe_name(&entry.key) {
                continue;
            }
            let text_path = dir.join(format!("{}.{TEXT_EXTENSION}", entry.key));
            match fs::read_to_string(&text_path) {
                Ok(text) => buffers.push(entry.restore(text)),
                Err(err) => warn!(key = entry.key, ?err, "Unsaved backup text is missing"),
            }
        }
        Ok(buffers)
    }

    /// Removes `slot` and everything in it. A missing slot is not an error.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Io`] if the folder exists but cannot be removed.
    pub fn remove_slot(&self, slot: &SlotId) -> Result<(), CoreError> {
        match fs::remove_dir_all(self.slot_dir(slot)) {
            Err(err) if err.kind() != ErrorKind::NotFound => Err(err.into()),
            _ => Ok(()),
        }
    }
}

fn read_manifest(path: &Path) -> Result<Option<Manifest>, CoreError> {
    let raw = match fs::read_to_string(path) {
        Ok(raw) => raw,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err.into()),
    };
    let manifest: Manifest = crate::toml_text::read(&raw)?;
    if manifest.version != MANIFEST_VERSION {
        return Err(CoreError::UnsupportedSchema {
            found: manifest.version,
            expected: MANIFEST_VERSION,
        });
    }
    Ok(Some(manifest))
}

/// Removes files of `dir` that are neither the manifest nor the text of one of `keys`
/// (texts of closed buffers, temporary files of an interrupted write).
fn remove_unlisted_files(dir: &Path, keys: &HashSet<&str>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        let listed = name == MANIFEST_NAME
            || name
                .strip_suffix(TEXT_EXTENSION)
                .and_then(|stem| stem.strip_suffix('.'))
                .is_some_and(|key| keys.contains(key));
        if !listed && let Err(err) = fs::remove_file(entry.path()) {
            warn!(
                file = name,
                ?err,
                "Could not remove an old unsaved backup file"
            );
        }
    }
}

/// Creates `dir` (and missing parents) readable by the user only.
fn create_private_dir(dir: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt as _;
        builder.mode(0o700);
    }
    builder.create(dir)
}

/// Writes `path` through a temporary sibling readable by the user only, then renames it into
/// place.
fn write_private(
    path: &Path,
    write: impl FnOnce(&mut BufWriter<File>) -> io::Result<()>,
) -> io::Result<()> {
    let temp = path.with_extension(TEMP_EXTENSION);
    let result = (|| {
        let mut options = OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt as _;
            options.mode(0o600);
        }
        let mut writer = BufWriter::with_capacity(64 * 1024, options.open(&temp)?);
        write(&mut writer)?;
        let file = writer
            .into_inner()
            .map_err(io::IntoInnerError::into_error)?;
        file.sync_all()?;
        crate::sharing::rename(&temp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

#[cfg(test)]
mod tests;
