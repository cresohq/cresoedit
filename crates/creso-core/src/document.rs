//! Rope-backed text document model with atomic file persistence.

use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use ropey::Rope;

use crate::image_size::{PixelSize, read_pixel_size};
use crate::{CoreError, FileKind, LanguageId};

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
fn normalize_line_endings(raw: &str) -> String {
    if raw.contains('\r') {
        raw.replace("\r\n", "\n").replace('\r', "\n")
    } else {
        raw.to_owned()
    }
}

/// Cheap, `Send`-safe O(1) structurally shared snapshot of a [`Document`]'s rope buffer.
///
/// Allows capturing open tab contents on the UI thread without copying strings, then materializing
/// them on a background executor thread (e.g. for identifier completion scanning).
#[derive(Debug, Clone)]
pub struct DocumentTextSnapshot(Rope);

impl DocumentTextSnapshot {
    /// Materializes the snapshot into a contiguous UTF-8 string (intended for background threads).
    #[must_use]
    pub fn into_string(self) -> String {
        self.0.to_string()
    }
}

/// Pure Rust representation of an open source file, untitled buffer, or image preview.
#[derive(Debug, Clone)]
pub struct Document {
    id: DocumentId,
    path: Option<PathBuf>,
    untitled_name: String,
    language: LanguageId,
    kind: FileKind,
    line_ending: LineEnding,
    rope: Rope,
    saved_snapshot: String,
    saved_line_ending: LineEnding,
    dirty: bool,
    byte_size: u64,
    pixel_size: Option<PixelSize>,
}

impl Document {
    /// Creates an empty untitled document.
    pub fn new_untitled(id: DocumentId, number: usize, language: LanguageId) -> Self {
        Self {
            id,
            path: None,
            untitled_name: format!("Untitled-{number}"),
            language,
            kind: FileKind::Text,
            line_ending: LineEnding::Lf,
            rope: Rope::new(),
            saved_snapshot: String::new(),
            saved_line_ending: LineEnding::Lf,
            dirty: false,
            byte_size: 0,
            pixel_size: None,
        }
    }

    /// Creates a pre-populated untitled document (e.g., demo or scratch buffer).
    pub fn new_scratch(
        id: DocumentId,
        name: impl Into<String>,
        language: LanguageId,
        content: &str,
    ) -> Self {
        let normalized = normalize_line_endings(content);
        let rope = Rope::from_str(&normalized);
        let byte_size = u64::try_from(normalized.len()).unwrap_or(0);
        let line_ending = LineEnding::detect(content);
        Self {
            id,
            path: None,
            untitled_name: name.into(),
            language,
            kind: FileKind::Text,
            line_ending,
            rope,
            saved_snapshot: normalized,
            saved_line_ending: line_ending,
            dirty: false,
            byte_size,
            pixel_size: None,
        }
    }

    /// Loads a file from disk into a [`Document`], choosing text or image preview by extension.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Io`] if reading the file fails (including non-UTF-8 text content).
    pub fn from_file(id: DocumentId, path: PathBuf) -> Result<Self, CoreError> {
        if FileKind::from_path(&path).is_image() {
            return Self::from_image_file(id, path);
        }

        let raw = fs::read_to_string(&path)?;
        let line_ending = LineEnding::detect(&raw);
        let normalized = normalize_line_endings(&raw);
        let language = LanguageId::from_path(&path);
        let rope = Rope::from_str(&normalized);
        let byte_size = u64::try_from(raw.len()).unwrap_or(0);

        Ok(Self {
            id,
            path: Some(path),
            untitled_name: String::new(),
            language,
            kind: FileKind::Text,
            line_ending,
            rope,
            saved_snapshot: normalized,
            saved_line_ending: line_ending,
            dirty: false,
            byte_size,
            pixel_size: None,
        })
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
            let line_ending = LineEnding::detect(&raw);
            let normalized = normalize_line_endings(&raw);
            let language = LanguageId::from_path(&path);
            let rope = Rope::from_str(&normalized);
            return Ok(Self {
                id,
                path: Some(path),
                untitled_name: String::new(),
                language,
                kind: FileKind::Image,
                line_ending,
                rope,
                saved_snapshot: normalized,
                saved_line_ending: line_ending,
                dirty: false,
                byte_size,
                pixel_size: None,
            });
        }

        let pixel_size = read_pixel_size(&path);
        Ok(Self {
            id,
            path: Some(path),
            untitled_name: String::new(),
            language: LanguageId::PlainText,
            kind: FileKind::Image,
            line_ending: LineEnding::Lf,
            rope: Rope::new(),
            saved_snapshot: String::new(),
            saved_line_ending: LineEnding::Lf,
            dirty: false,
            byte_size,
            pixel_size,
        })
    }

    /// Returns the unique document identifier.
    pub const fn id(&self) -> DocumentId {
        self.id
    }

    /// Reassigns the internal document identifier when registering an async-loaded buffer.
    pub(crate) const fn set_id(&mut self, id: DocumentId) {
        self.id = id;
    }

    /// Returns the associated file path on disk, if saved.
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// Returns the short tab label (filename or untitled name).
    pub fn display_name(&self) -> String {
        self.path
            .as_deref()
            .and_then(Path::file_name)
            .and_then(|name| name.to_str())
            .map_or_else(|| self.untitled_name.clone(), ToOwned::to_owned)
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

    /// Returns `true` when the path is an SVG (preview + editable source).
    pub fn is_svg(&self) -> bool {
        self.path.as_deref().is_some_and(FileKind::is_svg_path)
    }

    /// Returns `true` when the document has an editable text buffer (including SVG source).
    pub fn can_edit_text(&self) -> bool {
        !self.is_image() || self.is_svg()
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
    pub const fn set_language(&mut self, language: LanguageId) {
        self.language = language;
    }

    /// Returns the line ending style used when saving.
    pub const fn line_ending(&self) -> LineEnding {
        self.line_ending
    }

    /// Toggles between LF and CRLF line endings and marks the document dirty if changed.
    pub fn toggle_line_ending(&mut self) {
        self.line_ending = match self.line_ending {
            LineEnding::Lf => LineEnding::Crlf,
            LineEnding::Crlf => LineEnding::Lf,
        };
        self.refresh_dirty();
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
        DocumentTextSnapshot(self.rope.clone())
    }

    /// Returns the total byte length of the normalized text currently stored in the rope.
    #[must_use]
    pub fn text_byte_len(&self) -> usize {
        self.rope.len_bytes()
    }

    /// Returns `true` when this document exceeds byte-size or line-length limits for Wasm
    /// Tree-sitter syntax highlighting (such as huge SQL dumps or minified bundles).
    #[must_use]
    pub fn exceeds_syntax_highlight_limits(&self) -> bool {
        if self.rope.len_bytes() > crate::MAX_SYNTAX_HIGHLIGHT_BYTES {
            return true;
        }
        self.rope
            .lines()
            .any(|line| line.len_bytes() > crate::MAX_SYNTAX_HIGHLIGHT_LINE_BYTES)
    }

    /// Returns a reference to the underlying [`Rope`] buffer.
    pub const fn rope(&self) -> &Rope {
        &self.rope
    }

    /// Returns the number of lines in the document (always at least 1).
    pub fn line_count(&self) -> usize {
        self.rope.len_lines()
    }

    /// Returns the total Unicode scalar character count.
    pub fn char_count(&self) -> usize {
        self.rope.len_chars()
    }

    /// Synchronizes the rope buffer with updated editor text and recalculates dirty state.
    ///
    /// No-op for raster image previews (no text buffer).
    pub fn sync_content(&mut self, updated_text: &str) {
        if !self.can_edit_text() {
            return;
        }
        let normalized = normalize_line_endings(updated_text);
        self.dirty =
            normalized != self.saved_snapshot || self.line_ending != self.saved_line_ending;
        self.rope = Rope::from_str(&normalized);
    }

    /// Saves the document to its current path using atomic write-and-rename.
    ///
    /// Raster image previews are already on disk and return their path without rewriting bytes.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::UnsavedPath`] if the document has no path yet, or
    /// [`CoreError::Io`] if writing or renaming fails.
    pub fn save(&mut self) -> Result<PathBuf, CoreError> {
        let path = self.path.clone().ok_or(CoreError::UnsavedPath)?;
        if self.is_image() && !self.is_svg() {
            return Ok(path);
        }
        self.save_as(path.clone())?;
        Ok(path)
    }

    /// Saves the document to `target_path` atomically, updating path, language, and dirty state.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Io`] if writing the temporary file, syncing, or renaming fails.
    /// Raster image documents cannot be saved as text and return [`CoreError::UnsavedPath`].
    pub fn save_as(&mut self, target_path: PathBuf) -> Result<(), CoreError> {
        if self.is_image() && !self.is_svg() {
            return Err(CoreError::UnsavedPath);
        }
        let normalized = self.rope.to_string();
        let encoded = self.line_ending.encode(&normalized);
        atomic_write(&target_path, encoded.as_bytes())?;
        self.mark_saved_at(target_path);
        Ok(())
    }

    /// Updates in-memory metadata after bytes have already been persisted asynchronously.
    pub fn mark_saved_at(&mut self, target_path: PathBuf) {
        self.rebind_path(target_path);
        self.mark_saved_snapshot(self.rope.to_string(), self.line_ending);
    }

    /// Records the normalized text and line endings written by a completed save.
    /// Newer buffer changes remain dirty.
    pub fn mark_saved_snapshot(&mut self, text: String, line_ending: LineEnding) {
        self.saved_snapshot = text;
        self.saved_line_ending = line_ending;
        let extra_bytes = match line_ending {
            LineEnding::Lf => 0,
            LineEnding::Crlf => self
                .saved_snapshot
                .bytes()
                .filter(|byte| *byte == b'\n')
                .count(),
        };
        self.byte_size = u64::try_from(self.saved_snapshot.len().saturating_add(extra_bytes))
            .unwrap_or(self.byte_size);
        self.refresh_dirty();
    }

    fn refresh_dirty(&mut self) {
        self.dirty =
            self.line_ending != self.saved_line_ending || self.rope != self.saved_snapshot.as_str();
    }

    /// Rebinds the document to a new path on disk (e.g., after renaming a file or parent folder)
    /// without altering its in-memory text or dirty state.
    /// Keeping the same path also keeps the currently selected language.
    pub fn rebind_path(&mut self, new_path: PathBuf) {
        if self.path.as_deref() == Some(new_path.as_path()) {
            return;
        }
        self.kind = FileKind::from_path(&new_path);
        self.language = LanguageId::from_path(&new_path);
        self.path = Some(new_path);
    }
}

/// Writes `bytes` to a sibling temporary file, syncs it, and atomically renames it into place.
///
/// # Errors
///
/// Returns [`CoreError::Io`] if any filesystem operation fails.
pub fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), CoreError> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("file");
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |dur| dur.as_nanos());
    let temp_name = format!(".{file_name}.creso-tmp-{}-{nanos}", std::process::id());
    let temp_path = parent.join(temp_name);

    let write_result = (|| -> Result<(), std::io::Error> {
        let mut file = File::create(&temp_path)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        fs::rename(&temp_path, path)?;
        Ok(())
    })();

    if let Err(err) = write_result {
        let _ = fs::remove_file(&temp_path);
        return Err(CoreError::Io(err));
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use std::error::Error;
    use std::fs;

    use proptest::prelude::*;
    use tempfile::tempdir;

    use super::{Document, DocumentId, LineEnding};
    use crate::{FileKind, LanguageId};

    #[test]
    fn dirty_state_clears_when_reverted_to_saved_content() {
        let mut doc = Document::new_scratch(
            DocumentId::new(1),
            "demo.rs",
            LanguageId::Rust,
            "fn main() {}\n",
        );
        assert!(!doc.is_dirty());

        doc.sync_content("fn main() { let x = 1; }\n");
        assert!(doc.is_dirty());

        doc.sync_content("fn main() {}\n");
        assert!(!doc.is_dirty());
    }

    #[test]
    fn atomic_save_preserves_crlf_and_detects_language() -> Result<(), Box<dyn Error>> {
        let dir = tempdir()?;
        let file_path = dir.path().join("controller.php");
        fs::write(&file_path, "<?php\r\necho 'hi';\r\n")?;

        let mut doc = Document::from_file(DocumentId::new(2), file_path.clone())?;
        assert_eq!(doc.language(), LanguageId::Php);
        assert_eq!(doc.line_ending(), LineEnding::Crlf);
        assert_eq!(doc.text(), "<?php\necho 'hi';\n");
        assert!(!doc.is_dirty());

        doc.sync_content("<?php\necho 'updated';\n");
        assert!(doc.is_dirty());
        doc.save()?;
        assert!(!doc.is_dirty());

        let disk = fs::read_to_string(&file_path)?;
        assert_eq!(disk, "<?php\r\necho 'updated';\r\n");
        Ok(())
    }

    #[test]
    fn saving_untitled_without_path_returns_error() {
        let mut doc = Document::new_untitled(DocumentId::new(3), 1, LanguageId::PlainText);
        assert!(doc.save().is_err());
    }

    #[test]
    fn saving_preserves_the_language_until_the_path_changes() -> Result<(), Box<dyn Error>> {
        let dir = tempdir()?;
        let path = dir.path().join("script.txt");
        fs::write(&path, "echo hello\n")?;
        let mut doc = Document::from_file(DocumentId::new(6), path.clone())?;
        doc.set_language(LanguageId::Shell);
        doc.sync_content("echo goodbye\n");
        doc.rebind_path(path.clone());
        assert_eq!(doc.language(), LanguageId::Shell);
        assert!(doc.is_dirty());

        doc.save()?;
        assert_eq!(doc.language(), LanguageId::Shell);
        assert!(!doc.is_dirty());
        assert_eq!(fs::read_to_string(path)?, "echo goodbye\n");

        doc.save_as(dir.path().join("script.py"))?;
        assert_eq!(doc.language(), LanguageId::Python);
        Ok(())
    }

    #[test]
    fn from_file_opens_images_without_reading_utf8() -> Result<(), Box<dyn Error>> {
        let dir = tempdir()?;
        let file_path = dir.path().join("preview.png");
        // Minimal valid 1×1 PNG.
        #[rustfmt::skip]
        let png: &[u8] = &[
            0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44,
            0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00, 0x00, 0x90,
            0x77, 0x53, 0xDE, 0x00, 0x00, 0x00, 0x0C, 0x49, 0x44, 0x41, 0x54, 0x08, 0xD7, 0x63, 0xF8,
            0xFF, 0xFF, 0x3F, 0x00, 0x05, 0xFE, 0x02, 0xFE, 0xA7, 0x35, 0x81, 0x84, 0x00, 0x00, 0x00,
            0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
        ];
        fs::write(&file_path, png)?;

        let doc = Document::from_file(DocumentId::new(4), file_path.clone())?;
        assert!(doc.is_image());
        assert!(!doc.is_svg());
        assert!(!doc.can_edit_text());
        assert_eq!(doc.kind(), FileKind::Image);
        assert_eq!(doc.path(), Some(file_path.as_path()));
        assert_eq!(doc.text(), "");
        assert_eq!(doc.byte_size(), u64::try_from(png.len())?);
        assert_eq!(doc.pixel_size(), Some(crate::PixelSize::new(1, 1)));
        assert!(!doc.is_dirty());
        Ok(())
    }

    #[test]
    fn from_file_loads_svg_source_for_code_view() -> Result<(), Box<dyn Error>> {
        let dir = tempdir()?;
        let file_path = dir.path().join("logo.svg");
        let svg = "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"16\" height=\"16\"/>\n";
        fs::write(&file_path, svg)?;

        let mut doc = Document::from_file(DocumentId::new(5), file_path.clone())?;
        assert!(doc.is_image());
        assert!(doc.is_svg());
        assert!(doc.can_edit_text());
        assert_eq!(doc.language(), LanguageId::Html);
        assert_eq!(doc.text(), svg);
        assert_eq!(doc.byte_size(), u64::try_from(svg.len())?);
        assert_eq!(doc.pixel_size(), None);

        doc.sync_content("<svg/>\n");
        assert!(doc.is_dirty());
        doc.save()?;
        assert!(!doc.is_dirty());
        assert_eq!(fs::read_to_string(&file_path)?, "<svg/>\n");
        Ok(())
    }

    #[test]
    fn line_ending_changes_remain_dirty_after_syncing_text() -> Result<(), Box<dyn Error>> {
        let dir = tempdir()?;
        let path = dir.path().join("mixed.txt");
        fs::write(&path, "one\r\ntwo\rthree\n")?;
        let mut doc = Document::from_file(DocumentId::new(1), path.clone())?;
        assert_eq!(doc.line_ending(), LineEnding::Crlf);
        assert_eq!(doc.text(), "one\ntwo\nthree\n");
        doc.toggle_line_ending();
        doc.sync_content("one\ntwo\nthree\n");
        assert!(doc.is_dirty());
        doc.toggle_line_ending();
        assert!(!doc.is_dirty());
        doc.toggle_line_ending();
        doc.save()?;
        let reloaded = Document::from_file(doc.id(), path)?;
        assert_eq!(reloaded.line_ending(), LineEnding::Lf);
        assert_eq!(reloaded.text(), doc.text());
        assert!(!reloaded.is_dirty());
        Ok(())
    }

    #[test]
    fn utf8_bom_and_unicode_survive_save_and_invalid_utf8_is_refused() -> Result<(), Box<dyn Error>>
    {
        let dir = tempdir()?;
        let path = dir.path().join("note.txt");
        let unicode = "\u{feff}e\u{301}🦀\r\n";
        fs::write(&path, unicode)?;
        let mut doc = Document::from_file(DocumentId::new(1), path.clone())?;
        doc.save()?;
        assert_eq!(fs::read(&path)?, unicode.as_bytes());

        for bytes in [&b"prefix\xf0\x9f"[..], &b"\xff\xfet\x00"[..]] {
            fs::write(&path, bytes)?;
            let result = Document::from_file(doc.id(), path.clone());
            assert!(
                matches!(result, Err(crate::CoreError::Io(error)) if error.kind() == std::io::ErrorKind::InvalidData)
            );
            assert_eq!(fs::read(&path)?, bytes);
        }
        Ok(())
    }

    #[test]
    fn failed_save_as_keeps_document_and_existing_files() -> Result<(), Box<dyn Error>> {
        let dir = tempdir()?;
        let path = dir.path().join("source.txt");
        fs::write(&path, "saved")?;
        let mut doc = Document::from_file(DocumentId::new(1), path.clone())?;
        doc.sync_content("unsaved");
        assert!(doc.save_as(dir.path().to_path_buf()).is_err());
        assert_eq!(doc.path(), Some(path.as_path()));
        assert_eq!(doc.text(), "unsaved");
        assert!(doc.is_dirty());
        assert_eq!(fs::read_to_string(&path)?, "saved");
        Ok(())
    }

    #[test]
    fn asynchronous_save_tracks_the_written_revision_and_its_line_endings() {
        let mut doc =
            Document::new_scratch(DocumentId::new(1), "note", LanguageId::PlainText, "old\n");
        doc.sync_content("new\n");
        doc.toggle_line_ending();
        doc.mark_saved_snapshot("old\n".to_owned(), LineEnding::Lf);
        assert_eq!(doc.byte_size(), 4);
        assert_eq!(doc.text(), "new\n");
        assert!(doc.is_dirty());
        doc.sync_content("old\n");
        assert!(doc.is_dirty());
        doc.toggle_line_ending();
        assert!(!doc.is_dirty());
    }

    proptest! {
        #[test]
        fn lf_documents_round_trip_losslessly(content in "[^\r]{0,512}") {
            let dir = tempdir().map_err(|e| TestCaseError::fail(e.to_string()))?;
            let path = dir.path().join("roundtrip.rs");

            let mut doc = Document::new_untitled(DocumentId::new(10), 1, LanguageId::Rust);
            doc.sync_content(&content);
            doc.save_as(path.clone()).map_err(|e| TestCaseError::fail(e.to_string()))?;

            let reloaded = Document::from_file(DocumentId::new(11), path)
                .map_err(|e| TestCaseError::fail(e.to_string()))?;
            prop_assert_eq!(reloaded.text(), content);
            prop_assert!(!reloaded.is_dirty());
        }

        #[test]
        fn crlf_documents_round_trip_losslessly(
            lines in prop::collection::vec("[^\r\n]{0,64}", 1..16),
            final_newline in any::<bool>(),
        ) {
            let dir = tempdir()?;
            let path = dir.path().join("roundtrip.txt");
            let mut content = lines.join("\n");
            if final_newline {
                content.push('\n');
            }
            let mut doc = Document::new_untitled(DocumentId::new(10), 1, LanguageId::PlainText);
            doc.toggle_line_ending();
            doc.sync_content(&content);
            doc.save_as(path.clone())?;
            prop_assert_eq!(fs::read_to_string(&path)?, content.replace('\n', "\r\n"));
            let reloaded = Document::from_file(doc.id(), path)?;
            prop_assert_eq!(reloaded.text(), content);
            prop_assert!(!reloaded.is_dirty());
        }

        #[test]
        fn undo_and_redo_snapshots_are_dirty_only_away_from_the_saved_revision(
            history in prop::collection::vec("[^\r]{0,64}", 2..12),
        ) {
            let mut doc = Document::new_untitled(DocumentId::new(10), 1, LanguageId::PlainText);
            let saved = history.get(history.len() / 2).ok_or_else(|| TestCaseError::fail("missing revision"))?;
            doc.mark_saved_snapshot(saved.clone(), LineEnding::Lf);
            for text in history.iter().chain(history.iter().rev()).chain(&history) {
                doc.sync_content(text);
                prop_assert_eq!(&doc.text(), text);
                prop_assert_eq!(doc.is_dirty(), text != saved);
            }
        }
    }

    #[test]
    fn text_snapshot_is_isolated_from_subsequent_edits() {
        let mut doc = Document::new_untitled(DocumentId::new(99), 1, LanguageId::Rust);
        doc.sync_content("fn before() {}\n");
        let snapshot = doc.text_snapshot();
        doc.sync_content("fn after() {}\n");
        assert_eq!(snapshot.into_string(), "fn before() {}\n");
        assert_eq!(doc.text(), "fn after() {}\n");
    }

    #[test]
    fn detects_documents_exceeding_syntax_highlight_limits() {
        let mut normal = Document::new_untitled(DocumentId::new(100), 1, LanguageId::Sql);
        normal.sync_content("SELECT 1;\nSELECT 2;\n");
        assert_eq!(normal.text_byte_len(), 20);
        assert!(!normal.exceeds_syntax_highlight_limits());

        let mut wide = Document::new_untitled(DocumentId::new(101), 2, LanguageId::Sql);
        wide.sync_content(&"x".repeat(crate::MAX_SYNTAX_HIGHLIGHT_LINE_BYTES + 1));
        assert!(wide.exceeds_syntax_highlight_limits());
    }
}
