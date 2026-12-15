//! Custom editors of session extensions (`ui.editors`): file tabs whose content an extension
//! supplies as rows.
//!
//! Opening a file with an editor starts (or reuses) one session per window and extension with
//! purpose [`editors::PURPOSE`] and opens the file as a handle. Every open document keeps the
//! session alive; closing the last one ends the process. All calls here block: run them on a
//! background executor.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use creso_extension_api::editors::{self, InputParams, OpenParams, RowsParams, SaveParams, method};
pub use creso_extension_api::editors::{
    Align, Canvas, CanvasPoint, CanvasUpdate, Cell, CellText, Changed, Column, Effect, Input,
    Layout, Modifiers, Overlay, PageSize, PointerAction, Prompt, Region, Replacement, Row, Rows,
    Selection, Shortcut, Style, Surface, TextUpdate, TileFormat, Tone, Tool, Transaction,
};
mod canvas;
pub use canvas::{MAX_SCALE, MIN_SCALE, TilePixels, TileRequest, decode as decode_tile};
mod recovery;
pub use recovery::Recovery;
mod transfer;
pub use creso_extension_api::editors::MAX_CELL;
mod text;
use serde::Deserialize;
use serde::de::DeserializeOwned;
pub use text::{TextDelta, TextSync, validate_transaction};

use crate::ExtensionError;
use crate::session::{
    CallOptions, ResourceHandle, Session, SessionConfig, SessionEnd, SessionKey, SessionProgram,
    SessionRegistry,
};

/// Time allowed for opening, reloading and saving a file.
const FILE_DEADLINE: Duration = Duration::from_secs(60);
/// Time allowed for rows and input; an editor that needs longer should answer early and
/// finish later.
const QUICK_DEADLINE: Duration = Duration::from_secs(10);

/// Clipboard operations can read the entire file, just like a search.
const fn input_deadline(input: &Input) -> Duration {
    match input {
        Input::Copy
        | Input::Cut
        | Input::Submit { .. }
        | Input::Command { .. }
        | Input::Answer { .. } => FILE_DEADLINE,
        _ => QUICK_DEADLINE,
    }
}

/// Most file extensions per editor.
const MAX_EXTENSIONS: usize = 64;

/// An `[[editors]]` entry of a package manifest.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EditorContribution {
    /// Id local to the package, sent when a file opens.
    pub id: String,
    /// Name in **Open With** menus.
    pub title: String,
    /// File extensions without the dot, matched without case (`["csv", "tsv"]`).
    #[serde(default)]
    pub extensions: Vec<String>,
    /// Also offered for files that look binary and that no other tab type shows.
    #[serde(default)]
    pub binary: bool,
    /// Show another view of the host's UTF-8 buffer, sharing its undo and save path.
    #[serde(default)]
    pub text_buffer: bool,
    /// Opens matching files by default. Otherwise it is only offered in **Open With**.
    #[serde(default = "default_true")]
    pub default: bool,
    /// What the tab shows: a grid of rows (default) or a canvas of tiles.
    #[serde(default)]
    pub surface: Surface,
}

const fn default_true() -> bool {
    true
}

impl EditorContribution {
    /// Checks the id, title and file extensions.
    ///
    /// # Errors
    /// Names the broken rule.
    pub fn validate(&self) -> Result<(), String> {
        if self.binary && self.text_buffer {
            return Err("a text buffer editor cannot open binary files".into());
        }
        if self.text_buffer && self.surface == Surface::Canvas {
            return Err("a text buffer editor cannot draw a canvas".into());
        }
        if !creso_extension_api::session::valid_name(&self.id) {
            return Err(format!("invalid editor id “{}”", self.id));
        }
        if !creso_extension_api::ui::valid_text(&self.title, 64) {
            return Err(format!("invalid title for editor “{}”", self.id));
        }
        if self.extensions.is_empty() && !self.binary {
            return Err(format!("editor “{}” opens no files", self.id));
        }
        let valid_extension = |extension: &String| {
            !extension.is_empty()
                && extension.len() <= 32
                && extension
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
                && !extension.starts_with('.')
        };
        if self.extensions.len() > MAX_EXTENSIONS || !self.extensions.iter().all(valid_extension) {
            return Err(format!("invalid file extensions for editor “{}”", self.id));
        }
        Ok(())
    }

    /// Whether this editor opens files named `name`: by extension (`data.csv`), or a dotfile
    /// named after one (`.env` for `env`).
    pub fn matches(&self, name: &str) -> bool {
        let lower = name.to_ascii_lowercase();
        self.extensions.iter().any(|extension| {
            lower
                .strip_suffix(&extension.to_ascii_lowercase())
                .and_then(|stem| stem.strip_suffix('.'))
                .is_some()
        })
    }
}

/// The custom editors of one extension in one window.
#[derive(Debug)]
pub struct ExtensionEditors {
    recovery: bool,
    key: SessionKey,
    program: SessionProgram,
    editors: Vec<EditorContribution>,
    registry: Arc<SessionRegistry>,
}

impl ExtensionEditors {
    /// The editors of extension `extension_id`. Starts nothing.
    pub fn new(
        window: u64,
        extension_id: &str,
        program: SessionProgram,
        editors: &[EditorContribution],
        registry: Arc<SessionRegistry>,
    ) -> Self {
        Self {
            recovery: false,
            key: SessionKey {
                window,
                extension_id: extension_id.to_owned(),
                purpose: editors::PURPOSE.to_owned(),
            },
            program,
            editors: editors.to_vec(),
            registry,
        }
    }

    /// Request in-memory recovery for new file handles. Off by default.
    #[must_use]
    pub const fn with_recovery(mut self, enabled: bool) -> Self {
        self.recovery = enabled;
        self
    }

    /// Package id of the extension.
    pub fn extension_id(&self) -> &str {
        &self.key.extension_id
    }

    /// Its editors in manifest order.
    pub fn editors(&self) -> &[EditorContribution] {
        &self.editors
    }

    /// Opens `path` with editor `editor`. Starts the session when no document of this extension
    /// is open. Blocking.
    ///
    /// # Errors
    /// Fails for an unknown editor, a session that cannot start, a refused file and an invalid
    /// layout.
    pub fn open(&self, editor: &str, path: &str) -> Result<(OpenDocument, Layout), ExtensionError> {
        let requested = self.recovery
            && self
                .editors
                .iter()
                .any(|e| e.id == editor && !e.text_buffer);
        let before = requested.then(|| recovery::Version::at(path)).flatten();
        let (mut document, layout) = self.open_handle(editor, path, requested)?;
        if requested && let Some(format) = &layout.recovery_format {
            document.recovery = Some(Recovery::new(&self.key, editor, path, format, before)?);
        }
        Ok((document, layout))
    }

    fn open_handle(
        &self,
        editor: &str,
        path: &str,
        recovery: bool,
    ) -> Result<(OpenDocument, Layout), ExtensionError> {
        let Some(contribution) = self.editors.iter().find(|known| known.id == editor) else {
            return Err(ExtensionError::Provider(format!("Unknown editor {editor}")));
        };
        let config = SessionConfig {
            required: vec![editors::CAPABILITY.to_owned()],
            ..SessionConfig::new(editors::PURPOSE)
        };
        let session = self
            .registry
            .acquire(&self.key, || Session::start(&self.program, &config))?;
        let handle = session.open_handle()?;
        let document = OpenDocument {
            recovery: None,
            text_buffer: contribution.text_buffer,
            canvas: contribution.surface == Surface::Canvas,
            tiles: canvas::TileFiles::default(),
            session,
            handle,
            busy: Mutex::new(()),
        };
        let params = OpenParams {
            full_cells: true,
            recovery,
            editor: editor.to_owned(),
            path: path.to_owned(),
        };
        let layout: Layout = document.request(method::OPEN, &params, FILE_DEADLINE)?;
        document.check_layout(&layout)?;
        Ok((document, layout))
    }
}

/// One open file. Dropping it releases the handle; the last one ends the session.
#[derive(Debug)]
pub struct OpenDocument {
    recovery: Option<Recovery>,
    text_buffer: bool,
    /// Draws tiles instead of rows (`surface = "canvas"`).
    canvas: bool,
    tiles: canvas::TileFiles,
    session: Arc<Session>,
    handle: ResourceHandle,
    /// Input is applied one at a time, in order.
    busy: Mutex<()>,
}

impl OpenDocument {
    /// Keep a cheap reference in the tab across process loss. Holds no process or handle.
    pub fn recovery(&self) -> Option<Recovery> {
        self.recovery.clone()
    }

    /// The session handle that names this document, for routing dialog answers to it.
    pub const fn handle(&self) -> creso_extension_api::session::Handle {
        self.handle.handle()
    }

    /// Whether the document draws tiles instead of rows.
    pub const fn is_canvas(&self) -> bool {
        self.canvas
    }

    /// Checks `layout` and that it matches the editor's surface.
    pub(super) fn check_layout(&self, layout: &Layout) -> Result<(), ExtensionError> {
        validate_layout(layout)?;
        if layout.canvas.is_some() == self.canvas {
            Ok(())
        } else {
            Err(invalid("the layout does not match the editor's surface"))
        }
    }

    /// The channel closes when this document or its process ends. Subscribe once per tab.
    pub fn watch_end(&self) -> async_channel::Receiver<()> {
        self.handle.watch_end()
    }

    fn request<T: DeserializeOwned>(
        &self,
        method: &str,
        params: &impl serde::Serialize,
        deadline: Duration,
    ) -> Result<T, ExtensionError> {
        let params = serde_json::to_value(params).map_err(ExtensionError::Request)?;
        let options = CallOptions {
            handle: Some(self.handle.handle()),
            ..CallOptions::within(deadline)
        };
        let answer = self.session.request(method, params, options)?;
        Ok(serde_json::from_value(answer)?)
    }

    /// Rows `start..start + count` (fewer at the end). Blocking.
    ///
    /// # Errors
    /// Fails for a stopped session, a timeout and an invalid answer.
    pub fn rows(&self, start: u64, count: u32) -> Result<Rows, ExtensionError> {
        // A text mirror is inconsistent between chunks of a snapshot.
        let _turn = self
            .text_buffer
            .then(|| self.busy.lock().unwrap_or_else(PoisonError::into_inner));
        let count = count.min(u32::try_from(editors::MAX_ROWS).unwrap_or(u32::MAX));
        let mut rows = Vec::new();
        let mut remaining = count;
        while remaining > 0 {
            let params = RowsParams {
                start: start.saturating_add(rows.len() as u64),
                count: remaining,
            };
            let part: Rows = self.request(method::ROWS, &params, QUICK_DEADLINE)?;
            part.validate(remaining).map_err(invalid)?;
            if rows.is_empty() && part.rows.len() == count as usize {
                return Ok(part);
            }
            let received =
                u32::try_from(part.rows.len()).map_err(|_| invalid("invalid row count"))?;
            rows.extend(part.rows);
            if received == 0 {
                break;
            }
            remaining -= received;
        }
        Ok(Rows { rows })
    }

    /// Sends user input and returns what changed. Inputs are applied in the order they are
    /// sent. Blocking.
    ///
    /// # Errors
    /// Fails for a stopped session, a timeout and an invalid answer.
    pub fn input(
        &self,
        input: Input,
        selection: Selection,
        visible_rows: u32,
    ) -> Result<Effect, ExtensionError> {
        self.input_on_page(input, selection, visible_rows, None)
    }

    /// [`Self::input`] for a canvas editor, with the page in the middle of the view.
    ///
    /// # Errors
    /// Fails for a stopped session, a timeout and an invalid answer.
    pub fn input_on_page(
        &self,
        input: Input,
        selection: Selection,
        visible_rows: u32,
        view_page: Option<u32>,
    ) -> Result<Effect, ExtensionError> {
        let _turn = self.busy.lock().unwrap_or_else(PoisonError::into_inner);
        let deadline = input_deadline(&input);
        let clipboard = matches!(input, Input::Copy | Input::Cut)
            .then(tempfile::NamedTempFile::new)
            .transpose()
            .map_err(ExtensionError::Io)?;
        let mut params = InputParams {
            clipboard_path: clipboard
                .as_ref()
                .and_then(|file| file.path().to_str().map(str::to_owned)),
            input,
            selection,
            visible_rows,
            view_page,
        };
        if self.recovery.is_some() {
            recovery::check_size(&params)?;
        }
        let mut effect = self.input_reply(&params, deadline)?;
        params.clipboard_path = None;
        if effect.clipboard.is_none()
            && let Some(file) = clipboard
        {
            effect.clipboard = read_clipboard(file)?;
        }
        if effect.transaction.is_some() && !self.text_buffer {
            return Err(invalid("unexpected text transaction"));
        }
        self.check_effect(&effect)?;
        if let (Some(journal), Some(action)) = (&self.recovery, &effect.recovery) {
            journal.record(params, action)?;
        }
        Ok(effect)
    }

    /// Writes the document to its file, or to `path` for Save As. Blocking.
    ///
    /// # Errors
    /// Fails for a stopped session, a timeout, a failed write and an invalid answer.
    pub fn save(&self, path: Option<&str>) -> Result<Effect, ExtensionError> {
        if self.text_buffer {
            return Err(invalid("the host saves text buffers"));
        }
        let _turn = self.busy.lock().unwrap_or_else(PoisonError::into_inner);
        let params = SaveParams {
            path: path.map(str::to_owned),
        };
        if let Some(journal) = &self.recovery {
            journal.check_save(path)?;
        }
        let effect: Effect = self.request(method::SAVE, &params, FILE_DEADLINE)?;
        self.check_effect(&effect)?;
        if let Some(journal) = &self.recovery {
            journal.saved(path);
        }
        Ok(effect)
    }

    /// Reads the file again after another program changed it. Blocking.
    ///
    /// # Errors
    /// Fails for a stopped session, a timeout and an invalid layout.
    pub fn reload(&self) -> Result<Layout, ExtensionError> {
        if self.text_buffer {
            return Err(invalid("the host reloads text buffers"));
        }
        let _turn = self.busy.lock().unwrap_or_else(PoisonError::into_inner);
        let layout: Layout =
            self.request(method::RELOAD, &serde_json::Value::Null, FILE_DEADLINE)?;
        self.check_layout(&layout)?;
        if let Some(journal) = &self.recovery {
            journal.reset()?;
        }
        Ok(layout)
    }

    /// Why a limit stopped the extension's process, for the notice on the tab. `None` for a crash
    /// or any other ending.
    pub fn limit_notice(&self) -> Option<&'static str> {
        self.session.end_reason().and_then(SessionEnd::notice)
    }

    /// Whether the extension's process still runs.
    pub fn is_running(&self) -> bool {
        self.session.is_running()
    }
}

/// Read the original handle, never a path chosen or replaced by an extension.
fn read_clipboard(file: tempfile::NamedTempFile) -> Result<Option<String>, ExtensionError> {
    use std::io::Read as _;
    let mut text = String::new();
    file.take(editors::MAX_CLIPBOARD as u64 + 1)
        .read_to_string(&mut text)
        .map_err(ExtensionError::Io)?;
    if text.len() > editors::MAX_CLIPBOARD {
        return Err(invalid("oversized clipboard"));
    }
    Ok((!text.is_empty()).then_some(text))
}

fn invalid(error: &'static str) -> ExtensionError {
    tracing::debug!(target: "creso_extensions::editors", %error, "rejected editor answer");
    ExtensionError::InvalidResponse
}

fn validate_layout(layout: &Layout) -> Result<(), ExtensionError> {
    layout.validate().map_err(invalid)
}

impl OpenDocument {
    fn check_effect(&self, effect: &Effect) -> Result<(), ExtensionError> {
        if let Some(layout) = &effect.layout {
            self.check_layout(layout)?;
        }
        if let Some(update) = &effect.canvas {
            if !self.canvas {
                return Err(invalid("canvas update for a grid editor"));
            }
            update.validate().map_err(invalid)?;
        }
        validate_effect(effect)
    }
}

fn validate_effect(effect: &Effect) -> Result<(), ExtensionError> {
    let text_ok = [&effect.status, &effect.message, &effect.prompt_message]
        .into_iter()
        .flatten()
        .all(|text| editors::valid_text(text));
    // Clipboard text may span lines; keep it within the message limit of the protocol.
    let clipboard_ok = effect
        .clipboard
        .as_ref()
        .is_none_or(|text| text.len() <= editors::MAX_CLIPBOARD);
    if text_ok && clipboard_ok {
        Ok(())
    } else {
        Err(invalid("invalid effect text"))
    }
}

#[cfg(test)]
mod tests {
    use super::EditorContribution;

    #[test]
    fn clipboard_files_are_bounded_and_removed() -> Result<(), Box<dyn std::error::Error>> {
        let file = tempfile::NamedTempFile::new()?;
        let path = file.path().to_owned();
        std::fs::write(&path, "large text")?;
        assert_eq!(super::read_clipboard(file)?.as_deref(), Some("large text"));
        assert!(!path.exists());
        let file = tempfile::NamedTempFile::new()?;
        file.as_file()
            .set_len(super::editors::MAX_CLIPBOARD as u64 + 1)?;
        assert!(super::read_clipboard(file).is_err());
        Ok(())
    }

    #[test]
    fn copying_and_cutting_get_the_file_deadline() {
        use super::{FILE_DEADLINE, Input, QUICK_DEADLINE, input_deadline};
        assert_eq!(input_deadline(&Input::Copy), FILE_DEADLINE);
        assert_eq!(input_deadline(&Input::Cut), FILE_DEADLINE);
        assert_eq!(input_deadline(&Input::Select), QUICK_DEADLINE);
    }

    fn editor(extensions: &[&str], binary: bool) -> EditorContribution {
        EditorContribution {
            id: "grid".into(),
            title: "Grid".into(),
            extensions: extensions.iter().map(|ext| (*ext).to_owned()).collect(),
            binary,
            text_buffer: false,
            default: true,
            surface: super::Surface::Grid,
        }
    }

    #[test]
    fn validates_editor_entries() {
        let mut text = editor(&["csv"], true);
        text.text_buffer = true;
        assert!(text.validate().is_err());
        text.binary = false;
        assert_eq!(text.validate(), Ok(()));
        assert_eq!(editor(&["csv"], false).validate(), Ok(()));
        assert_eq!(editor(&[], true).validate(), Ok(()));
        assert!(editor(&[], false).validate().is_err());
        assert!(editor(&[".csv"], false).validate().is_err());
        assert!(editor(&["c sv"], false).validate().is_err());
        let mut bad_id = editor(&["csv"], false);
        bad_id.id = "has space".into();
        assert!(bad_id.validate().is_err());
        let mut canvas = editor(&["ppm"], false);
        canvas.surface = super::Surface::Canvas;
        assert_eq!(canvas.validate(), Ok(()));
        canvas.text_buffer = true;
        assert!(canvas.validate().is_err());
    }

    #[test]
    fn matches_file_extensions_without_case() {
        let csv = editor(&["csv", "tar.gz"], false);
        assert!(csv.matches("data.CSV"));
        assert!(csv.matches("backup.tar.gz"));
        assert!(!csv.matches("csv"));
        assert!(csv.matches(".csv"), "a dotfile named after the extension");
        assert!(!csv.matches("data.csvx"));
    }
}
