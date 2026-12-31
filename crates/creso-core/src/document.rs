//! Rope-backed text document model with atomic file persistence.
//!
//! The document rope is the same `ropey` type the editor widget uses, so syncing editor changes,
//! taking save snapshots, and remembering the saved revision are O(1) structural clones that share
//! one copy of the text in memory instead of re-materializing it on every keystroke.

use std::borrow::Cow;
use std::fs;
use std::path::{Path, PathBuf};

use ropey::{LineType, Rope};

use crate::encoding::{DecodeError, OpenEncoding, TextEncoding};
use crate::image_size::{PixelSize, read_pixel_size};
use crate::{CoreError, FileKind, LanguageId};

mod atomic;
mod copy;
mod disk_stamp;
mod language;
mod persist;

pub use atomic::{
    ATOMIC_SAVE_TEMP_MARKER, ReadOnlyPolicy, atomic_create_with, atomic_write, atomic_write_with,
    atomic_write_with_policy,
};
pub use copy::{FileCopy, copy_file_contents};
pub use disk_stamp::{DiskStamp, ensure_unchanged_on_disk};
pub use persist::DocumentTextSnapshot;
pub use viewer_open::ReloadSpec;

/// Strongly-typed identifier for an open document.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DocumentId(u64);

impl DocumentId {
    /// Creates a new document identifier from a raw monotonically increasing number.
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    /// Returns the raw numeric identifier.
    pub const fn raw(self) -> u64 {
        self.0
    }
}

/// Line ending style detected from or written to disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LineEnding {
    /// Unix line feed (`\n`).
    #[default]
    Lf,
    /// Windows carriage return + line feed (`\r\n`).
    Crlf,
}

impl LineEnding {
    /// Detects the predominant line ending style from raw text.
    pub fn detect(raw: &str) -> Self {
        let crlf_count = raw.matches("\r\n").count();
        let total_lf = raw.matches('\n').count();
        if crlf_count > 0 && crlf_count * 2 >= total_lf {
            Self::Crlf
        } else {
            Self::Lf
        }
    }

    /// Short display label for the status bar.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Lf => "LF",
            Self::Crlf => "CRLF",
        }
    }

    /// Serializes `\n`-normalized text using this line ending convention.
    pub fn encode(self, normalized: &str) -> String {
        match self {
            Self::Lf => normalized.to_owned(),
            Self::Crlf => normalized.replace('\n', "\r\n"),
        }
    }
}

/// Normalizes CRLF and lone CR sequences to Unix LF for consistent in-memory editing.
///
/// Borrows the input unchanged when it contains no carriage returns (the common case), so loading
/// a large LF file does not duplicate it.
fn normalize_line_endings(raw: &str) -> Cow<'_, str> {
    if raw.contains('\r') {
        Cow::Owned(raw.replace("\r\n", "\n").replace('\r', "\n"))
    } else {
        Cow::Borrowed(raw)
    }
}

/// Returns `true` when any chunk of `rope` contains a carriage return.
#[must_use]
pub fn rope_contains_cr(rope: &Rope) -> bool {
    rope.chunks().any(|chunk| chunk.as_bytes().contains(&b'\r'))
}

/// Pure Rust representation of an open source file, untitled buffer, or image preview.
#[derive(Debug, Clone)]
pub struct Document {
    id: DocumentId,
    path: Option<PathBuf>,
    /// Resolved path of `path` (symlinks and `..` followed), stored once when the file is read off
    /// the UI thread. `None` when it equals `path` or is not known (e.g. after a rename).
    canonical_path: Option<PathBuf>,
    untitled_name: String,
    language: LanguageId,
    language_choice: Option<Box<str>>,
    kind: FileKind,
    /// Whether `rope` holds the file's text. Fixed when the file is read: a viewer tab (raster
    /// image, video, custom editor) keeps no text, also after a rename to a text name, so its
    /// empty placeholder is never saved over the file.
    has_text: bool,
    line_ending: LineEnding,
    /// Encoding the file was read in and is saved in.
    encoding: TextEncoding,
    rope: Rope,
    /// Text of the last saved (or loaded) revision. Shares its chunks with `rope` until edited.
    saved: Rope,
    saved_line_ending: LineEnding,
    saved_encoding: TextEncoding,
    dirty: bool,
    byte_size: u64,
    pixel_size: Option<PixelSize>,
    /// The file's stamp when this text was last read from or written to `path`; `None` when
    /// unknown (untitled, remote, renamed). A save refuses to overwrite a file whose stamp differs.
    disk_stamp: Option<DiskStamp>,
}

impl Document {
    fn text_document(
        id: DocumentId,
        path: Option<PathBuf>,
        untitled_name: String,
        language: LanguageId,
        kind: FileKind,
        raw: &str,
        byte_size: u64,
    ) -> Self {
        let line_ending = LineEnding::detect(raw);
        let rope = Rope::from_str(&normalize_line_endings(raw));
        let has_text = path
            .as_deref()
            .map_or(kind == FileKind::Text, |path| kind.opens_as_text(path));
        Self {
            id,
            has_text,
            path,
            canonical_path: None,
            untitled_name,
            language,
            language_choice: None,
            kind,
            line_ending,
            encoding: TextEncoding::Utf8,
            saved: rope.clone(),
            rope,
            saved_line_ending: line_ending,
            saved_encoding: TextEncoding::Utf8,
            dirty: false,
            byte_size,
            pixel_size: None,
            disk_stamp: None,
        }
    }

    /// Creates an empty untitled document.
    pub fn new_untitled(id: DocumentId, number: usize, language: LanguageId) -> Self {
        Self::text_document(
            id,
            None,
            format!("Untitled-{number}"),
            language,
            FileKind::Text,
            "",
            0,
        )
    }

    /// Creates an empty untitled document with a given tab name (an untitled tab brought back
    /// from a backup keeps its name).
    pub fn new_untitled_named(
        id: DocumentId,
        name: impl Into<String>,
        language: LanguageId,
    ) -> Self {
        Self::text_document(id, None, name.into(), language, FileKind::Text, "", 0)
    }

    /// Creates an empty text document for `path`, a file that does not exist yet. The file is
    /// written by the first save.
    pub fn new_at_path(id: DocumentId, path: PathBuf) -> Self {
        let language = LanguageId::from_path(&path);
        Self::text_document(
            id,
            Some(path),
            String::new(),
            language,
            FileKind::Text,
            "",
            0,
        )
    }

    /// Creates a pre-populated untitled document (e.g., demo or scratch buffer).
    pub fn new_scratch(
        id: DocumentId,
        name: impl Into<String>,
        language: LanguageId,
        content: &str,
    ) -> Self {
        let mut doc =
            Self::text_document(id, None, name.into(), language, FileKind::Text, content, 0);
        doc.byte_size = u64::try_from(doc.rope.len()).unwrap_or(0);
        doc
    }

    /// Loads a file from disk into a [`Document`], choosing text or image preview by extension.
    /// The encoding of a text file is detected from its bytes.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Io`] if reading the file fails, or [`CoreError::Decode`] if the file
    /// looks binary or is a PDF.
    pub fn from_file(id: DocumentId, path: PathBuf) -> Result<Self, CoreError> {
        Self::from_file_with(id, path, OpenEncoding::Detect)
    }

    /// Loads a file like [`Self::from_file`], choosing the encoding of a text file as `encoding`
    /// says (a reload keeps the encoding the tab had; Reopen with Encoding forces one).
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Io`] if reading the file fails, or [`CoreError::Decode`] if the file
    /// looks binary or is invalid in the exact encoding.
    pub fn from_file_with(
        id: DocumentId,
        path: PathBuf,
        encoding: OpenEncoding,
    ) -> Result<Self, CoreError> {
        let remote = creso_ssh::is_remote(&path);
        match FileKind::from_path(&path) {
            FileKind::Text => {}
            _ if remote => return Err(CoreError::Io(remote_preview_unsupported())),
            FileKind::Image => return Self::from_image_file(id, path),
            // No built-in tab: an extension editor opens it like any binary file.
            FileKind::Pdf => return Err(CoreError::Decode(DecodeError::Binary)),
            kind @ (FileKind::Video | FileKind::Audio) => {
                return Self::from_viewer_file(id, path, kind);
            }
            FileKind::Custom => return Self::from_custom_file(id, path),
        }

        let bytes = if remote {
            creso_ssh::ops::read(&path)?
        } else {
            viewer_open::read_local(&path, encoding)?
        };
        let byte_size = u64::try_from(bytes.len()).unwrap_or(0);
        let decoded = encoding.decode(bytes)?;
        let language = LanguageId::from_path(&path);
        let mut doc = Self::text_document(
            id,
            Some(path),
            String::new(),
            language,
            FileKind::Text,
            &decoded.text,
            byte_size,
        );
        doc.encoding = decoded.encoding;
        doc.saved_encoding = decoded.encoding;
        // Read after the bytes: a write in between is missed here, never refused falsely.
        doc.record_disk_stamp();
        doc.resolve_canonical_path();
        Ok(doc)
    }

    /// Opens an image file for preview.
    ///
    /// Raster formats stay path-only. SVG files also load their UTF-8 source so Preview and Code
    /// views can share one tab. Raster pixel dimensions are read from headers when available.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Io`] if the path cannot be read as a regular file, or if an SVG cannot
    /// be decoded as UTF-8 text.
    pub fn from_image_file(id: DocumentId, path: PathBuf) -> Result<Self, CoreError> {
        let metadata = fs::metadata(&path)?;
        if !metadata.is_file() {
            return Err(CoreError::Io(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "path is not a regular file",
            )));
        }
        let byte_size = metadata.len();

        if FileKind::is_svg_path(&path) {
            let raw = fs::read_to_string(&path)?;
            let language = LanguageId::from_path(&path);
            let mut doc = Self::text_document(
                id,
                Some(path),
                String::new(),
                language,
                FileKind::Image,
                &raw,
                byte_size,
            );
            doc.record_disk_stamp();
            doc.resolve_canonical_path();
            return Ok(doc);
        }

        let pixel_size = read_pixel_size(&path);
        let mut doc = Self::text_document(
            id,
            Some(path),
            String::new(),
            LanguageId::PlainText,
            FileKind::Image,
            "",
            byte_size,
        );
        doc.pixel_size = pixel_size;
        doc.resolve_canonical_path();
        Ok(doc)
    }

    /// A document of `kind` without a text buffer, for a viewer that reads the file itself.
    fn from_viewer_file(id: DocumentId, path: PathBuf, kind: FileKind) -> Result<Self, CoreError> {
        let metadata = fs::metadata(&path)?;
        if !metadata.is_file() {
            return Err(CoreError::Io(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "path is not a regular file",
            )));
        }
        let mut doc = Self::text_document(
            id,
            Some(path),
            String::new(),
            LanguageId::PlainText,
            kind,
            "",
            metadata.len(),
        );
        doc.resolve_canonical_path();
        Ok(doc)
    }

    /// Returns the unique document identifier.
    pub const fn id(&self) -> DocumentId {
        self.id
    }

    /// Reassigns the internal document identifier when registering an async-loaded buffer
    /// or replacing a tab's buffer in place.
    pub const fn set_id(&mut self, id: DocumentId) {
        self.id = id;
    }

    /// Returns the associated file path on disk, if saved.
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// Returns the stored canonical path when it differs from [`Self::path`] (the file was opened
    /// through a symlink or a non-canonical path such as `/tmp` on macOS).
    pub fn canonical_path(&self) -> Option<&Path> {
        self.canonical_path.as_deref()
    }

    /// Returns `true` when `path` is this document's path or its stored canonical path.
    ///
    /// Compares stored values only and never touches the file system, so it is safe on the UI
    /// thread.
    pub fn refers_to(&self, path: &Path) -> bool {
        self.path.as_deref() == Some(path) || self.canonical_path.as_deref() == Some(path)
    }

    /// Stores `canonical` as the resolved form of the current path (computed off the UI thread,
    /// e.g. by a save task). Ignored for a document without a path.
    pub fn set_canonical_path(&mut self, canonical: Option<PathBuf>) {
        let Some(path) = self.path.as_deref() else {
            return;
        };
        self.canonical_path = canonical.filter(|canonical| canonical != path);
    }

    /// Resolves the current path on disk and stores it. Only called by constructors that already
    /// read the file, which run off the UI thread.
    fn resolve_canonical_path(&mut self) {
        let canonical = self
            .path
            .as_deref()
            .filter(|path| !creso_ssh::is_remote(path))
            .and_then(|path| path.canonicalize().ok());
        self.set_canonical_path(canonical);
    }

    /// Returns the short tab label (filename or untitled name).
    pub fn display_name(&self) -> String {
        self.path
            .as_deref()
            .and_then(Path::file_name)
            .and_then(|name| name.to_str())
            .map_or_else(|| self.untitled_name.clone(), ToOwned::to_owned)
    }

    /// Updates the tab label of a pathless document without touching its edits or undo history.
    pub fn rename_scratch(&mut self, name: String) {
        self.untitled_name = name;
    }

    /// Returns the active language for syntax highlighting.
    pub const fn language(&self) -> LanguageId {
        self.language
    }

    /// Returns the coarse content kind (text editor vs. image preview).
    pub const fn kind(&self) -> FileKind {
        self.kind
    }

    /// Returns `true` when this document should be shown in the image preview pane.
    pub const fn is_image(&self) -> bool {
        self.kind.is_image()
    }

    /// Returns `true` for video documents, which have no text buffer.
    pub const fn is_video(&self) -> bool {
        self.kind.is_video()
    }

    /// Returns `true` for videos and sound files, which the media player shows.
    pub const fn is_media(&self) -> bool {
        self.kind.is_media()
    }

    /// Returns `true` for files shown by an extension's custom editor.
    pub const fn is_custom(&self) -> bool {
        self.kind.is_custom()
    }

    /// Returns `true` for documents shown by a viewer without a text buffer (raster images,
    /// videos, and custom editors).
    pub const fn is_viewer_only(&self) -> bool {
        !self.has_text
    }

    /// Returns `true` for viewers that edit the file themselves and save it (extension editor
    /// tabs).
    pub const fn has_viewer_edits(&self) -> bool {
        self.kind.is_custom()
    }

    /// Sets the unsaved state of a document whose edits live outside the text buffer
    /// (extension editor tabs). Text documents keep their computed state.
    pub const fn set_viewer_dirty(&mut self, dirty: bool) {
        if self.has_viewer_edits() {
            self.dirty = dirty;
        }
    }

    /// Returns `true` when the path is an SVG whose source was loaded (preview + editable
    /// source). A raster image renamed to `.svg` keeps no text and is not one.
    pub fn is_svg(&self) -> bool {
        self.has_text && self.path.as_deref().is_some_and(FileKind::is_svg_path)
    }

    /// Returns `true` when the document has an editable text buffer (including SVG source).
    pub const fn can_edit_text(&self) -> bool {
        !self.is_viewer_only()
    }

    /// Returns the on-disk byte size captured when the file was loaded or last saved.
    pub const fn byte_size(&self) -> u64 {
        self.byte_size
    }

    /// Returns raster pixel dimensions when known (header-read at open time).
    pub const fn pixel_size(&self) -> Option<PixelSize> {
        self.pixel_size
    }

    /// Updates the syntax highlighting language manually.
    pub fn set_language(&mut self, language: LanguageId) {
        self.language_choice = Some(language.syntax_key().into());
        self.language = language;
    }

    /// Returns the line ending style used when saving.
    pub const fn line_ending(&self) -> LineEnding {
        self.line_ending
    }

    /// Returns the encoding the file was read in and is saved in.
    pub const fn encoding(&self) -> TextEncoding {
        self.encoding
    }

    /// Sets the encoding the next save writes; marks the document dirty if it differs from the
    /// file on disk.
    pub fn set_encoding(&mut self, encoding: TextEncoding) {
        if self.encoding != encoding {
            self.encoding = encoding;
            self.refresh_dirty();
        }
    }

    /// Toggles between LF and CRLF line endings and marks the document dirty if changed.
    pub fn toggle_line_ending(&mut self) {
        self.line_ending = match self.line_ending {
            LineEnding::Lf => LineEnding::Crlf,
            LineEnding::Crlf => LineEnding::Lf,
        };
        self.refresh_dirty();
    }

    /// Sets the line ending style used when saving; marks the document dirty if it changed.
    pub fn set_line_ending(&mut self, line_ending: LineEnding) {
        if self.line_ending != line_ending {
            self.line_ending = line_ending;
            self.refresh_dirty();
        }
    }

    /// Returns `true` if the buffer differs from the last saved snapshot.
    pub const fn is_dirty(&self) -> bool {
        self.dirty
    }

    /// Returns the full normalized text currently stored in the rope.
    pub fn text(&self) -> String {
        self.rope.to_string()
    }

    /// Returns an O(1) structurally shared snapshot of the rope for off-thread consumers.
    #[must_use]
    pub fn text_snapshot(&self) -> DocumentTextSnapshot {
        DocumentTextSnapshot {
            rope: self.rope.clone(),
            placeholder: !self.has_text,
        }
    }

    /// Returns an O(1) snapshot of the last saved (or loaded) text, the revision the unsaved
    /// edits started from.
    #[must_use]
    pub fn saved_snapshot(&self) -> DocumentTextSnapshot {
        DocumentTextSnapshot {
            rope: self.saved.clone(),
            placeholder: !self.has_text,
        }
    }

    /// Whether the last saved (or loaded) revision has this line ending and encoding.
    #[must_use]
    pub fn has_saved_format(&self, line_ending: LineEnding, encoding: TextEncoding) -> bool {
        self.saved_line_ending == line_ending && self.saved_encoding == encoding
    }

    /// Returns the total byte length of the normalized text currently stored in the rope.
    #[must_use]
    pub fn text_byte_len(&self) -> usize {
        self.rope.len()
    }

    /// Returns `true` when this document is in large-file mode (see
    /// [`crate::rope_exceeds_syntax_highlight_limits`]).
    #[must_use]
    pub fn exceeds_syntax_highlight_limits(&self) -> bool {
        crate::rope_exceeds_syntax_highlight_limits(&self.rope)
    }

    /// Returns `true` when the document gets syntax highlighting (see
    /// [`crate::rope_allows_syntax_highlighting`]).
    #[must_use]
    pub fn allows_syntax_highlighting(&self) -> bool {
        crate::rope_allows_syntax_highlighting(&self.rope)
    }

    /// Returns a reference to the underlying [`Rope`] buffer.
    pub const fn rope(&self) -> &Rope {
        &self.rope
    }

    /// Returns the number of lines in the document (always at least 1).
    pub fn line_count(&self) -> usize {
        self.rope.len_lines(LineType::LF)
    }

    /// Synchronizes the rope buffer with updated editor text and recalculates dirty state.
    ///
    /// No-op for raster image previews (no text buffer).
    pub fn sync_content(&mut self, updated_text: &str) {
        if !self.can_edit_text() {
            return;
        }
        self.rope = Rope::from_str(&normalize_line_endings(updated_text));
        self.refresh_dirty();
    }

    /// Adopts the editor's rope as the document text in O(1), sharing its chunks.
    ///
    /// Ropes containing carriage returns are normalized first (an O(n) fallback), so the document
    /// always stores `\n`-only text. Pass `known_lf_only = true` when the caller has already proven
    /// the rope is free of `\r` (for example by inspecting the inserted text of every edit since the
    /// last sync) to skip the scan.
    ///
    /// No-op for raster image previews (no text buffer).
    pub fn sync_rope(&mut self, rope: Rope, known_lf_only: bool) {
        if !self.can_edit_text() {
            return;
        }
        self.rope = if known_lf_only || !rope_contains_cr(&rope) {
            rope
        } else {
            Rope::from_str(&normalize_line_endings(&rope.to_string()))
        };
        self.refresh_dirty();
    }

    /// Records the snapshot, line endings, and encoding written by a completed save.
    /// Newer buffer changes remain dirty.
    pub fn mark_saved_snapshot(
        &mut self,
        snapshot: DocumentTextSnapshot,
        line_ending: LineEnding,
        encoding: TextEncoding,
    ) {
        self.byte_size =
            u64::try_from(snapshot.encoded_len(line_ending, encoding)).unwrap_or(self.byte_size);
        self.encoding = encoding;
        self.saved_encoding = encoding;
        self.saved = snapshot.rope;
        self.saved_line_ending = line_ending;
        self.refresh_dirty();
    }

    /// Recomputes the dirty flag. O(1) whenever the lengths differ (every insertion or deletion);
    /// only equal-length buffers need a chunk-wise comparison.
    fn refresh_dirty(&mut self) {
        self.dirty = self.line_ending != self.saved_line_ending
            || self.encoding != self.saved_encoding
            || self.rope.len() != self.saved.len()
            || self.rope != self.saved;
    }

    /// Rebinds the document to a new path on disk (e.g., after renaming a file or parent folder)
    /// without altering its in-memory text or dirty state.
    /// Keeping the same path also keeps the currently selected language.
    pub fn rebind_path(&mut self, new_path: PathBuf) {
        if self.path.as_deref() == Some(new_path.as_path()) {
            return;
        }
        // A viewer tab (extension editor, image, video) stays one; a text tab follows the new
        // extension while it still opens as text.
        self.kind = self.kind.after_rename(self.has_text, &new_path);
        self.language = LanguageId::from_path(&new_path);
        self.language_choice = None;
        self.path = Some(new_path);
        self.disk_stamp = None;
        // Resolving the new path would touch the disk on the UI thread; callers that know it
        // store it with `set_canonical_path`.
        self.canonical_path = None;
    }
}

/// Images, PDFs, videos, and sound files on SSH hosts open as files only once they can be streamed.
fn remote_preview_unsupported() -> std::io::Error {
    std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "images, PDFs, videos, and sound files cannot be previewed over SSH yet",
    )
}

#[cfg(test)]
mod remote_tests;
#[cfg(test)]
mod tests;
mod viewer_open;
