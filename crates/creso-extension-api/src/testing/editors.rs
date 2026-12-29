//! Files open in a custom editor.

use std::fs;
use std::io::Read as _;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::Duration;

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use super::{TestError, TestRecovery, TestSession};
use crate::editors::transfer::{self, Part, Receiver};
use crate::editors::{
    CAPABILITY, Cell, Effect, FILE_DEADLINE, Input, InputParams, Layout, MAX_CELL, MAX_CLIPBOARD,
    MAX_ROWS, MAX_TILE_BYTES, OpenParams, QUICK_DEADLINE, Rows, RowsParams, SaveParams, Selection,
    Tile, TileFormat, TileParams, method, valid_text,
};
use crate::session::{Handle, HostMessage, MAX_LINE};
use crate::settings::Settings;

/// The custom editors of one extension. All open documents share one process, which ends with
/// the last of them.
#[derive(Debug)]
pub struct TestEditors {
    program: PathBuf,
    settings: Settings,
    recovery: bool,
    text_buffer: bool,
    canvas: bool,
    session: Mutex<Weak<TestSession>>,
}

impl TestEditors {
    /// The editors of the extension with the executable `program`, for example
    /// `env!("CARGO_BIN_EXE_my-extension")`. Starts nothing.
    pub fn new(program: impl Into<PathBuf>) -> Self {
        Self {
            program: program.into(),
            settings: Settings::default(),
            recovery: false,
            text_buffer: false,
            canvas: false,
            session: Mutex::default(),
        }
    }

    /// Keeps unsaved edits for [`Self::reopen`], like the setting **Recover unsaved edits**.
    #[must_use]
    pub const fn with_recovery(mut self) -> Self {
        self.recovery = true;
        self
    }

    /// The editors have `text_buffer = true` in the manifest.
    #[must_use]
    pub const fn with_text_buffer(mut self) -> Self {
        self.text_buffer = true;
        self
    }

    /// The editors have `surface = "canvas"` in the manifest.
    #[must_use]
    pub const fn with_canvas(mut self) -> Self {
        self.canvas = true;
        self
    }

    /// The values of the extension's `[[settings]]` when its process starts.
    #[must_use]
    pub fn with_settings(mut self, settings: Settings) -> Self {
        self.settings = settings;
        self
    }

    /// The running process, or `None` when no document is open.
    pub fn session(&self) -> Option<Arc<TestSession>> {
        self.session
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .upgrade()
    }

    /// Kills the process, as after a crash or an update of the extension. Open documents stop
    /// working; the next one starts a new process.
    pub fn kill(&self) {
        if let Some(session) = self.session() {
            session.kill();
        }
    }

    fn running(&self) -> Result<Arc<TestSession>, TestError> {
        let mut current = self.session.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(session) = current.upgrade()
            && session.is_running()
        {
            return Ok(session);
        }
        let session = TestSession::start(&self.program, &[CAPABILITY], self.settings.clone())?;
        if session.capabilities().is_empty() {
            return Err(TestError::protocol("the extension has no custom editors"));
        }
        let session = Arc::new(session);
        *current = Arc::downgrade(&session);
        Ok(session)
    }

    /// Opens the file at `path` with the editor that has the manifest id `editor`.
    ///
    /// # Errors
    /// Fails when the process does not start, the extension refuses the file, or its layout is
    /// not valid.
    pub fn open(&self, editor: &str, path: &str) -> Result<(TestDocument, Layout), TestError> {
        let recovery = self.recovery && !self.text_buffer;
        let (mut document, layout) = self.open_handle(editor, path, recovery)?;
        if recovery && let Some(format) = &layout.recovery_format {
            document.keep_recovery(TestRecovery::new(editor, path, format)?);
        }
        Ok((document, layout))
    }

    pub(super) fn open_handle(
        &self,
        editor: &str,
        path: &str,
        recovery: bool,
    ) -> Result<(TestDocument, Layout), TestError> {
        let session = self.running()?;
        let document = TestDocument {
            handle: session.new_handle(),
            session,
            recovery: None,
            text_buffer: self.text_buffer,
            canvas: self.canvas,
        };
        let params = OpenParams::new(editor, path)
            .with_full_cells(true)
            .with_recovery(recovery);
        let layout: Layout = document.request(method::OPEN, &params)?;
        document.check_layout(&layout)?;
        Ok((document, layout))
    }
}

/// The picture of one canvas tile.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct TestTile {
    /// How `bytes` are stored.
    pub format: TileFormat,
    /// What the extension wrote. For [`TileFormat::Rgba`] exactly `width × height × 4` bytes.
    pub bytes: Vec<u8>,
}

/// One open file. Dropping it closes the tab.
#[derive(Debug)]
pub struct TestDocument {
    session: Arc<TestSession>,
    handle: Handle,
    recovery: Option<TestRecovery>,
    text_buffer: bool,
    canvas: bool,
}

impl Drop for TestDocument {
    fn drop(&mut self) {
        // Fails only when the process ended, which released everything.
        let _ = self.session.send(&HostMessage::release(self.handle));
    }
}

impl TestDocument {
    /// The unsaved edits, for [`TestEditors::reopen`]. `None` without
    /// [`TestEditors::with_recovery`] and for editors without [`Layout::recovery_format`].
    pub fn recovery(&self) -> Option<TestRecovery> {
        self.recovery.clone()
    }

    pub(super) fn keep_recovery(&mut self, recovery: TestRecovery) {
        self.recovery = Some(recovery);
    }

    /// The process, for dialogs and other messages that answer no request.
    pub fn session(&self) -> &TestSession {
        &self.session
    }

    /// The handle that names this document in messages.
    pub const fn handle(&self) -> Handle {
        self.handle
    }

    pub(super) const fn is_text_buffer(&self) -> bool {
        self.text_buffer
    }

    /// Sends any request about this document and waits up to [`FILE_DEADLINE`].
    ///
    /// # Errors
    /// As [`TestSession::call`].
    pub fn request<T: DeserializeOwned>(
        &self,
        method: &str,
        params: &(impl Serialize + ?Sized),
    ) -> Result<T, TestError> {
        self.request_within(FILE_DEADLINE, method, params)
    }

    fn request_within<T: DeserializeOwned>(
        &self,
        deadline: Duration,
        method: &str,
        params: &(impl Serialize + ?Sized),
    ) -> Result<T, TestError> {
        let handle = Some(self.handle);
        self.session.call_within(deadline, method, handle, params)
    }

    /// The rows from `start`, at most `count`. Asks again while the extension answers with
    /// fewer, as CresoEdit does.
    ///
    /// # Errors
    /// Fails as [`TestSession::call`] and for rows that break a limit.
    pub fn rows(&self, start: u64, count: u32) -> Result<Rows, TestError> {
        let mut rows = Vec::new();
        let mut remaining = count.min(u32::try_from(MAX_ROWS).unwrap_or(u32::MAX));
        while remaining > 0 {
            let params = RowsParams::new(start.saturating_add(rows.len() as u64), remaining);
            let part: Rows = self.request_within(QUICK_DEADLINE, method::ROWS, &params)?;
            part.validate(remaining).map_err(TestError::protocol)?;
            let received = u32::try_from(part.rows.len()).unwrap_or(u32::MAX);
            if received == 0 {
                break;
            }
            rows.extend(part.rows);
            remaining = remaining.saturating_sub(received);
        }
        Ok(Rows::new(rows))
    }

    /// Sends user input with the cursor and selection it happened at. `visible_rows` is the
    /// height of the tab.
    ///
    /// # Errors
    /// Fails as [`TestSession::call`] and for an effect that breaks a limit.
    pub fn input(
        &self,
        input: Input,
        selection: Selection,
        visible_rows: u32,
    ) -> Result<Effect, TestError> {
        self.send_input(InputParams::new(input, selection).with_visible_rows(visible_rows))
    }

    /// [`Self::input`] with every parameter, for example the visible page of a canvas.
    ///
    /// # Errors
    /// As [`Self::input`].
    pub fn send_input(&self, mut params: InputParams) -> Result<Effect, TestError> {
        let clipboard = matches!(params.input, Input::Copy | Input::Cut)
            .then(tempfile::NamedTempFile::new)
            .transpose()?;
        params.clipboard_path = clipboard
            .as_ref()
            .and_then(|file| file.path().to_str().map(str::to_owned));
        let mut effect: Effect = self.long_reply(self.send_params(&params)?)?;
        params.clipboard_path = None;
        if effect.clipboard.is_none()
            && let Some(file) = clipboard
        {
            let mut text = String::new();
            file.take(MAX_CLIPBOARD as u64 + 1)
                .read_to_string(&mut text)?;
            effect.clipboard = (!text.is_empty()).then_some(text);
        }
        if effect.transaction.is_some() && !self.text_buffer {
            return Err(TestError::protocol(
                "a text transaction without a text buffer",
            ));
        }
        self.check(&effect)?;
        if let (Some(recovery), Some(action)) = (&self.recovery, &effect.recovery) {
            recovery.record(params, action)?;
        }
        Ok(effect)
    }

    /// Sends the input, in parts when its JSON is larger than one message.
    fn send_params(&self, params: &InputParams) -> Result<Value, TestError> {
        let deadline = params.input.deadline();
        let json = serde_json::to_string(params)?;
        if self.recovery.is_some() && json.len() > MAX_LINE - 16384 {
            // One request has to hold it again when the edits are restored.
            return Err(TestError::protocol("an input too large to be recovered"));
        }
        let in_parts = json.len() > MAX_LINE - 4096
            && matches!(&params.input, Input::Submit { text, .. } if text.len() <= MAX_CELL);
        if !in_parts {
            return self.request_within(deadline, method::INPUT, params);
        }
        let mut offset = 0;
        loop {
            let part = transfer::part(&json, offset).map_err(TestError::protocol)?;
            offset += part.chunk.len();
            let reply: Value = self.request_within(deadline, method::INPUT_PART, &part)?;
            if offset == json.len() {
                return Ok(reply);
            }
        }
    }

    /// Reads the rest of a reply that comes in parts.
    fn long_reply<T: DeserializeOwned>(&self, mut value: Value) -> Result<T, TestError> {
        if value.get("chunk").is_none() {
            return Ok(serde_json::from_value(value)?);
        }
        let mut receiver = Receiver::default();
        loop {
            let part: Part = serde_json::from_value(value)?;
            if let Some(json) = receiver.push(part).map_err(TestError::protocol)? {
                return Ok(serde_json::from_str(&json)?);
            }
            value = self.request(method::CHUNK, &receiver.offset())?;
        }
    }

    /// The full editable text of a cell.
    ///
    /// # Errors
    /// Fails as [`TestSession::call`] and for text over [`MAX_CELL`].
    pub fn cell_text(&self, cell: Cell) -> Result<String, TestError> {
        let text: String = self.long_reply(self.request(method::CELL_TEXT, &cell)?)?;
        if text.len() > MAX_CELL {
            return Err(TestError::protocol("a cell over 1 MiB"));
        }
        Ok(text)
    }

    /// Writes the document to its file, or to `path` for **Save As**.
    ///
    /// # Errors
    /// Fails as [`TestSession::call`], for a text buffer (the host saves those), and with
    /// [`TestError::Conflict`] when restored edits would replace a file they do not belong to.
    pub fn save(&self, path: Option<&str>) -> Result<Effect, TestError> {
        self.owns_file()?;
        if let Some(recovery) = &self.recovery {
            recovery.check_save(path)?;
        }
        let params = SaveParams::new(path.map(str::to_owned));
        let effect: Effect = self.request(method::SAVE, &params)?;
        self.check(&effect)?;
        if let Some(recovery) = &self.recovery {
            recovery.saved(path);
        }
        Ok(effect)
    }

    /// Reads the file again after another program changed it.
    ///
    /// # Errors
    /// Fails as [`TestSession::call`] and for a text buffer.
    pub fn reload(&self) -> Result<Layout, TestError> {
        self.owns_file()?;
        let layout: Layout = self.request(method::RELOAD, &Value::Null)?;
        self.check_layout(&layout)?;
        if let Some(recovery) = &self.recovery {
            recovery.reset()?;
        }
        Ok(layout)
    }

    fn owns_file(&self) -> Result<(), TestError> {
        if self.text_buffer {
            return Err(TestError::protocol(
                "the host saves and reloads text buffers",
            ));
        }
        Ok(())
    }

    /// The extension's description of its view before the user switches to the text, for
    /// [`Self::resume_view`].
    ///
    /// # Errors
    /// Fails as [`TestSession::call`] and for more than 64 KiB.
    pub fn capture_view(&self, selection: Selection, top: u64) -> Result<String, TestError> {
        let token: String = self.request(method::VIEW, &(selection, top))?;
        if token.len() > 65536 {
            return Err(TestError::protocol("a view over 64 KiB"));
        }
        Ok(token)
    }

    /// Restores a view; returns the effect and the first visible row.
    ///
    /// # Errors
    /// Fails as [`Self::input`] and for an effect that edits.
    pub fn resume_view(&self, token: &str) -> Result<(Effect, u64), TestError> {
        let (effect, top): (Effect, u64) = self.request(method::RESUME, token)?;
        self.check(&effect)?;
        if effect.transaction.is_some() || effect.clipboard.is_some() {
            return Err(TestError::protocol("restoring a view edits"));
        }
        Ok((effect, top))
    }

    /// Draws the rectangle `x, y, width, height` of page `page` at `scale`.
    ///
    /// # Errors
    /// Fails as [`TestSession::call`], and when the file is missing, over [`MAX_TILE_BYTES`], or
    /// has the wrong number of raw pixels.
    pub fn tile(
        &self,
        page: u32,
        scale: f32,
        (x, y): (u32, u32),
        (width, height): (u32, u32),
    ) -> Result<TestTile, TestError> {
        let folder = tempfile::tempdir()?;
        let path = folder.path().join("0.tile");
        let params = TileParams::new(page, scale, x, y, width, height, path.to_string_lossy());
        let Tile { format, .. } = self.request_within(QUICK_DEADLINE, method::TILE, &params)?;
        let bytes = fs::read(&path)?;
        let expected = u64::from(width) * u64::from(height) * 4;
        let len = bytes.len() as u64;
        if len > MAX_TILE_BYTES || (format == TileFormat::Rgba && len != expected) {
            return Err(TestError::protocol(format!("a tile of {len} bytes")));
        }
        Ok(TestTile { format, bytes })
    }

    pub(super) fn check_layout(&self, layout: &Layout) -> Result<(), TestError> {
        layout.validate().map_err(TestError::protocol)?;
        if layout.canvas.is_some() != self.canvas {
            return Err(TestError::protocol(
                "the layout does not match the editor's surface",
            ));
        }
        Ok(())
    }

    pub(super) fn check(&self, effect: &Effect) -> Result<(), TestError> {
        if let Some(layout) = &effect.layout {
            self.check_layout(layout)?;
        }
        if let Some(update) = &effect.canvas {
            if !self.canvas {
                return Err(TestError::protocol("a canvas update for a grid"));
            }
            update.validate().map_err(TestError::protocol)?;
        }
        for text in [&effect.status, &effect.message, &effect.prompt_message]
            .into_iter()
            .flatten()
        {
            if !valid_text(text) {
                return Err(TestError::protocol(format!("invalid text {text:?}")));
            }
        }
        if effect
            .clipboard
            .as_ref()
            .is_some_and(|text| text.len() > MAX_CLIPBOARD)
        {
            return Err(TestError::protocol("clipboard text over 8 MiB"));
        }
        Ok(())
    }
}
