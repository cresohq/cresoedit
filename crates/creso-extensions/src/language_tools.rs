//! Language tools of session extensions: linters and color tools that follow matching files.
//!
//! Linters and similar tools (`language.diagnostics`) report problems; color tools
//! (`language.colors`) report color literals.
//!
//! [`LanguageTools`] runs per window and extension. Opening the first matching document starts
//! (or reuses) one session with purpose [`language::PURPOSE`]; every open document holds a
//! handle; closing the last one or [`LanguageTools::stop`] ends the process. Matching is cheap
//! and safe on the UI thread. Every other call talks to the process and blocks: run them on a
//! background executor, one at a time per extension so the messages keep their order.

mod assist;
mod changes;
mod colors;
mod contribution;
mod decorations;
mod diagnostics;
mod navigation;
mod throttle;

use std::collections::HashMap;
use std::ops::Range;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use creso_core::Rope;
use creso_extension_api::language::assist::COMPLETION_BUDGET_MS;
use creso_extension_api::language::{
    self, CompleteParams, CompletionItem, Completions, FormatColorParams, FormatParams, Formatted,
    FormattedColor, Hover, HoverParams, OpenedParams, Report, SavedParams, TextScope, method,
};
use serde::de::DeserializeOwned;

pub use self::assist::{check_completions, completion_items, cursor_line, formatted_text};
pub use self::changes::{MAX_FULL_TEXT, PendingChanges, Update, excerpt};
pub use self::colors::{DocumentColors, check_colors};
pub use self::contribution::{LanguageToolContribution, MAX_TOOLS, validate_all};
pub use self::decorations::{
    DecorationKind, DocumentDecorations, GutterItem, HintItem, Item, ItemData, StoredSet,
    check_decorations,
};
pub use self::diagnostics::{DocumentDiagnostics, check_report};
pub use self::navigation::{
    DEFINITION_BUDGET, Navigation, PositionRequest, check_locations, group_by_file,
};
pub use self::throttle::{INTERVAL, Throttle};
use crate::ExtensionError;
use crate::session::{
    CallOptions, ResourceHandle, Session, SessionConfig, SessionKey, SessionProgram,
    SessionRegistry,
};

pub use creso_extension_api::language::{ColorDecoration, Diagnostic, Fix, Severity};

/// Time allowed for an extension to answer about a change.
const REPORT_DEADLINE: Duration = Duration::from_secs(30);
/// Time allowed for a hover answer; the pointer has usually moved on after that.
const HOVER_DEADLINE: Duration = Duration::from_secs(3);
/// Time the completion popup waits for an extension.
pub const COMPLETION_BUDGET: Duration = Duration::from_millis(COMPLETION_BUDGET_MS);
/// Time allowed to format a picked color; the user waits for it.
const FORMAT_COLOR_DEADLINE: Duration = Duration::from_secs(4);
/// Time allowed to acknowledge a closed document.
const CLOSE_DEADLINE: Duration = Duration::from_secs(2);

/// A document the host opens with a tool.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocumentInfo {
    /// Absolute path or `ssh://host/path`.
    pub path: String,
    /// Language key, for example `rust`.
    pub language: String,
}

/// A matching tool: its id and what text it needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolMatch {
    /// Id of the `[[language_tools]]` entry.
    pub tool: String,
    /// Full text or visible lines.
    pub scope: TextScope,
}

/// The language tools of one extension in one window.
#[derive(Debug)]
pub struct LanguageTools {
    key: SessionKey,
    program: SessionProgram,
    tools: Vec<LanguageToolContribution>,
    registry: Arc<SessionRegistry>,
    /// Whether sessions negotiate `language.decorations` (Settings → Editor).
    decorations: bool,
    state: Mutex<State>,
}

#[derive(Debug, Default)]
struct State {
    /// Decoration sets the user turned off, sent with every opened document.
    hidden_decorations: Vec<String>,
    session: Option<Arc<Session>>,
    documents: HashMap<u64, OpenDocument>,
    /// A completion or formatting request without an open document started the session: it
    /// keeps running after the last document closes, until [`LanguageTools::stop`].
    keep_alive: bool,
}

/// A completion request: the parameters and, when the document is open with these tools, its
/// host id so the request carries the document's handle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompletionRequest {
    /// Host id of the document, when it is open with these tools.
    pub document: Option<u64>,
    /// The document's revision.
    pub revision: u64,
    /// What the extension receives.
    pub params: CompleteParams,
}

/// A formatting request, like [`CompletionRequest`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormatRequest {
    /// Host id of the document, when it is open with these tools.
    pub document: Option<u64>,
    /// The document's revision.
    pub revision: u64,
    /// What the extension receives, including the whole text.
    pub params: FormatParams,
    /// How long the user waits for the result.
    pub deadline: Duration,
}

#[derive(Debug)]
struct OpenDocument {
    handle: ResourceHandle,
    scope: TextScope,
    /// Id of the `[[language_tools]]` entry that follows it.
    tool: String,
    path: String,
}

impl LanguageTools {
    /// Prepares the tools of `extension_id` for `window`. Starts nothing.
    ///
    /// # Errors
    /// Fails for invalid contributions.
    pub fn new(
        window: u64,
        extension_id: &str,
        program: SessionProgram,
        tools: &[LanguageToolContribution],
        registry: Arc<SessionRegistry>,
    ) -> Result<Self, ExtensionError> {
        if let Some(error) = tools.iter().find_map(|tool| tool.validate().err()) {
            return Err(ExtensionError::Manifest(error));
        }
        Ok(Self {
            key: SessionKey {
                window,
                extension_id: extension_id.to_owned(),
                purpose: language::PURPOSE.to_owned(),
            },
            program,
            tools: tools.to_vec(),
            registry,
            decorations: false,
            state: Mutex::new(State::default()),
        })
    }

    /// Lets sessions negotiate editor decorations. Off by default; call before the first
    /// document opens.
    #[must_use]
    pub const fn with_decorations(mut self, enabled: bool) -> Self {
        self.decorations = enabled;
        self
    }

    /// Whether sessions negotiate editor decorations.
    pub const fn decorations_enabled(&self) -> bool {
        self.decorations
    }

    /// Names the decoration sets the user turned off; documents opened from now on carry them.
    pub fn set_hidden_decorations(&self, sets: Vec<String>) {
        self.state().hidden_decorations = sets;
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Package id of the extension.
    pub fn extension_id(&self) -> &str {
        &self.key.extension_id
    }

    /// The first tool other than a color tool that handles a file named `name` with language
    /// key `language`. Cheap.
    pub fn tool_for(&self, name: &str, language: &str) -> Option<ToolMatch> {
        self.find_tool(|tool| !tool.colors && tool.matches(name, language))
    }

    /// The first color tool that handles a file named `name` with language key `language`.
    /// Cheap.
    pub fn color_tool_for(&self, name: &str, language: &str) -> Option<ToolMatch> {
        self.find_tool(|tool| tool.colors && tool.matches(name, language))
    }

    fn find_tool(&self, wanted: impl Fn(&LanguageToolContribution) -> bool) -> Option<ToolMatch> {
        self.tools
            .iter()
            .find(|tool| wanted(tool))
            .map(|tool| ToolMatch {
                tool: tool.id.clone(),
                scope: tool.text,
            })
    }

    /// Whether any tool reports colors. Cheap.
    pub fn has_color_tools(&self) -> bool {
        self.tools.iter().any(|tool| tool.colors)
    }

    /// The first tool that offers completions for a file named `name` with language key
    /// `language`. Color tools never get it: they only see files the color allowlist allows.
    /// Cheap.
    pub fn completion_tool(&self, name: &str, language: &str) -> Option<&LanguageToolContribution> {
        self.tools
            .iter()
            .find(|tool| tool.completion && !tool.colors && tool.matches(name, language))
    }

    /// The first tool that formats a file named `name` with language key `language`; never a
    /// color tool. Cheap.
    pub fn formatting_tool(&self, name: &str, language: &str) -> Option<&LanguageToolContribution> {
        self.tools
            .iter()
            .find(|tool| tool.formatting && !tool.colors && tool.matches(name, language))
    }

    /// The declared tools.
    pub fn tools(&self) -> &[LanguageToolContribution] {
        &self.tools
    }

    /// Whether the process runs.
    pub fn is_running(&self) -> bool {
        self.state()
            .session
            .as_ref()
            .is_some_and(|session| session.is_running())
    }

    /// Documents open with the extension.
    pub fn open_documents(&self) -> usize {
        self.state().documents.len()
    }

    /// Opens `document` (a host id, unique in this window) with `tool` at `revision`, starting
    /// the session when it is the first. Blocks until the extension answers.
    ///
    /// # Errors
    /// Fails for an unknown tool, a session that cannot start, a file too large for a full-text
    /// tool and an invalid answer.
    pub fn open(
        &self,
        document: u64,
        tool: &str,
        info: &DocumentInfo,
        revision: u64,
        text: &Rope,
        visible: Option<Range<usize>>,
    ) -> Result<Report, ExtensionError> {
        let scope = self
            .tools
            .iter()
            .find(|known| known.id == tool)
            .map(|known| known.text)
            .ok_or_else(|| ExtensionError::Provider(format!("Unknown language tool {tool}")))?;
        let full = scope == TextScope::Full;
        if full && text.len() > MAX_FULL_TEXT {
            return Err(ExtensionError::Provider(
                "The file is too large for this language tool".into(),
            ));
        }
        let params = OpenedParams {
            tool: tool.to_owned(),
            path: info.path.clone(),
            language: info.language.clone(),
            length: text.len(),
            text: full.then(|| text.to_string()),
            visible: (!full).then(|| excerpt(text, visible)),
            hidden_decorations: if self.decorations {
                self.state().hidden_decorations.clone()
            } else {
                Vec::new()
            },
        };
        let session = self.session()?;
        let handle = session.open_handle()?;
        let id = handle.handle();
        let replaced = self.state().documents.insert(
            document,
            OpenDocument {
                handle,
                scope,
                tool: tool.to_owned(),
                path: info.path.clone(),
            },
        );
        drop(replaced);
        let options = CallOptions {
            deadline: REPORT_DEADLINE,
            handle: Some(id),
            revision: Some(revision),
        };
        let report = self
            .call::<Report>(&session, method::OPENED, &params, options)
            .and_then(|report| checked(report, text));
        if report.is_err() {
            self.forget(document);
        }
        report
    }

    /// Sends the changes in `update`. Blocks until the extension answers.
    ///
    /// # Errors
    /// Fails when the document is not open, the session stopped or the answer is invalid.
    pub fn change(&self, document: u64, update: &Update) -> Result<Report, ExtensionError> {
        let (session, handle, scope) = self.document(document)?;
        let params = update
            .params(scope)
            .map_err(|reason| ExtensionError::Provider(reason.to_owned()))?;
        let options = CallOptions {
            deadline: REPORT_DEADLINE,
            handle: Some(handle),
            revision: Some(update.revision),
        };
        self.call::<Report>(&session, method::CHANGED, &params, options)
            .and_then(|report| checked(report, &update.text))
    }

    /// Reports that `document` was saved to `path` at `revision`. Blocks.
    ///
    /// # Errors
    /// Fails when the document is not open, the session stopped or the answer is invalid.
    pub fn saved(
        &self,
        document: u64,
        revision: u64,
        path: &str,
        text: &Rope,
    ) -> Result<Report, ExtensionError> {
        let (session, handle, _) = self.document(document)?;
        let options = CallOptions {
            deadline: REPORT_DEADLINE,
            handle: Some(handle),
            revision: Some(revision),
        };
        let params = SavedParams {
            path: path.to_owned(),
        };
        self.call::<Report>(&session, method::SAVED, &params, options)
            .and_then(|report| checked(report, text))
    }

    /// Asks for hover text at `offset`. `None` when the extension has none or does not answer
    /// hovers. Blocks for at most a few seconds.
    ///
    /// # Errors
    /// Fails when the document is not open, the session stopped or the answer is invalid.
    pub fn hover(
        &self,
        document: u64,
        revision: u64,
        offset: usize,
    ) -> Result<Option<Hover>, ExtensionError> {
        let (session, handle, _) = self.document(document)?;
        if !session.supports(language::HOVER_CAPABILITY) {
            return Ok(None);
        }
        let options = CallOptions {
            deadline: HOVER_DEADLINE,
            handle: Some(handle),
            revision: Some(revision),
        };
        let hover: Option<Hover> =
            self.call(&session, method::HOVER, &HoverParams { offset }, options)?;
        if hover
            .as_ref()
            .is_some_and(|hover| hover.validate().is_err())
        {
            return Err(ExtensionError::InvalidResponse);
        }
        Ok(hover)
    }

    /// Asks for completions, waiting at most [`COMPLETION_BUDGET`] and only while
    /// `keep_waiting` returns `true`. `text` is the document at the request's revision. Starts
    /// the session when needed. An empty list when the extension did not negotiate completion.
    /// Blocks.
    ///
    /// # Errors
    /// Fails when the session cannot start or stopped, on timeouts, cancellation and invalid
    /// answers.
    pub fn complete(
        &self,
        request: &CompletionRequest,
        text: &Rope,
        keep_waiting: impl Fn() -> bool,
    ) -> Result<Vec<CompletionItem>, ExtensionError> {
        let (session, handle) = self.target(request.document)?;
        if !session.supports(language::COMPLETION_CAPABILITY) {
            return Ok(Vec::new());
        }
        let options = CallOptions {
            deadline: COMPLETION_BUDGET,
            handle,
            revision: Some(request.revision),
        };
        let params = serde_json::to_value(&request.params).map_err(ExtensionError::Request)?;
        let value = session
            .call(method::COMPLETE, params, options)?
            .wait_while(keep_waiting)?;
        let answer: Option<Completions> = self.parse(value)?;
        completion_items(answer, request.params.offset, text).map_err(|reason| {
            tracing::debug!(extension = %self.key.extension_id, %reason, "rejected completions");
            ExtensionError::InvalidResponse
        })
    }

    /// Asks the extension to format `request.params.text`. Returns the new text, or `None`
    /// when nothing changes. Starts the session when needed. Blocks up to the deadline.
    ///
    /// # Errors
    /// Fails when the session cannot start or stopped, the extension does not format, the text
    /// is too large, on timeouts, error answers and invalid answers.
    pub fn format(&self, request: &FormatRequest) -> Result<Option<String>, ExtensionError> {
        if request.params.text.len() > MAX_FULL_TEXT {
            return Err(ExtensionError::Provider(
                "The file is too large for this formatter".into(),
            ));
        }
        let (session, handle) = self.target(request.document)?;
        if !session.supports(language::FORMATTING_CAPABILITY) {
            return Err(ExtensionError::Provider(
                "The extension does not format documents".into(),
            ));
        }
        let options = CallOptions {
            deadline: request.deadline,
            handle,
            revision: Some(request.revision),
        };
        let answer: Option<Formatted> =
            self.call(&session, method::FORMAT, &request.params, options)?;
        formatted_text(&request.params.text, answer).map_err(|reason| {
            tracing::debug!(extension = %self.key.extension_id, %reason, "rejected formatting");
            ExtensionError::InvalidResponse
        })
    }

    /// Asks the color tool `tool` to write `rgba` in the notation of `literal`, the text of a
    /// color it reported for `document` at `revision`. `None` when it does not recognize the
    /// literal. Blocks for at most a few seconds.
    ///
    /// # Errors
    /// Fails when the document is not open, the session stopped or does not report colors, on
    /// timeouts, error answers and invalid answers.
    pub fn format_color(
        &self,
        document: u64,
        revision: u64,
        params: &FormatColorParams,
    ) -> Result<Option<String>, ExtensionError> {
        let (session, handle, _) = self.document(document)?;
        if !session.supports(language::COLORS_CAPABILITY) {
            return Err(ExtensionError::Provider(
                "The extension does not format colors".into(),
            ));
        }
        let options = CallOptions {
            deadline: FORMAT_COLOR_DEADLINE,
            handle: Some(handle),
            revision: Some(revision),
        };
        let answer: Option<FormattedColor> =
            self.call(&session, method::FORMAT_COLOR, params, options)?;
        if let Some(Err(reason)) = answer.as_ref().map(FormattedColor::validate) {
            tracing::debug!(extension = %self.key.extension_id, %reason, "rejected color");
            return Err(ExtensionError::InvalidResponse);
        }
        Ok(answer.map(|answer| answer.text))
    }

    /// The session and handle for a request about `document`: its handle when it is open here,
    /// otherwise no handle, and the session started and kept alive when needed.
    fn target(
        &self,
        document: Option<u64>,
    ) -> Result<(Arc<Session>, Option<creso_extension_api::session::Handle>), ExtensionError> {
        if let Some((session, handle, _)) =
            document.and_then(|document| self.document(document).ok())
        {
            return Ok((session, Some(handle)));
        }
        let session = self.session()?;
        self.state().keep_alive = true;
        Ok((session, None))
    }

    /// Whether the session negotiated hover answers.
    pub fn answers_hover(&self) -> bool {
        self.state()
            .session
            .as_ref()
            .is_some_and(|session| session.supports(language::HOVER_CAPABILITY))
    }

    /// Tells the extension that `document` closed and releases its handle. Closing the last
    /// document ends the session. Blocks until the extension answers, at most a few seconds.
    pub fn close(&self, document: u64) {
        let Ok((session, handle, _)) = self.document(document) else {
            return;
        };
        let options = CallOptions {
            deadline: CLOSE_DEADLINE,
            handle: Some(handle),
            revision: None,
        };
        // Answered before the handle is released; a failed answer changes nothing.
        if let Ok(call) = session.call(method::CLOSED, serde_json::Value::Null, options) {
            let _ = call.wait();
        }
        drop(session);
        self.forget(document);
    }

    /// Ends the session and forgets every document, for example when the extension or the
    /// feature is turned off.
    pub fn stop(&self) {
        let (session, documents) = {
            let mut state = self.state();
            state.keep_alive = false;
            (state.session.take(), std::mem::take(&mut state.documents))
        };
        drop(documents);
        if let Some(session) = session {
            session.disable();
        }
    }

    fn forget(&self, document: u64) {
        let released = {
            let mut state = self.state();
            let removed = state.documents.remove(&document);
            let session = if state.documents.is_empty() && !state.keep_alive {
                state.session.take()
            } else {
                None
            };
            (removed, session)
        };
        // Dropped outside the lock: the last owner closes the process in the background.
        drop(released);
    }

    fn document(
        &self,
        document: u64,
    ) -> Result<
        (
            Arc<Session>,
            creso_extension_api::session::Handle,
            TextScope,
        ),
        ExtensionError,
    > {
        let state = self.state();
        let open = state
            .documents
            .get(&document)
            .ok_or_else(|| ExtensionError::Provider("The document is not open".into()))?;
        let session = state.session.clone().ok_or(ExtensionError::Stopped)?;
        Ok((session, open.handle.handle(), open.scope))
    }

    /// The running session, started for the first document.
    fn session(&self) -> Result<Arc<Session>, ExtensionError> {
        let running = self.state().session.clone();
        if let Some(session) = running {
            if session.is_running() {
                return Ok(session);
            }
            return Err(ExtensionError::Stopped);
        }
        let mut optional: Vec<String> = [
            language::HOVER_CAPABILITY,
            language::COMPLETION_CAPABILITY,
            language::FORMATTING_CAPABILITY,
            language::COLORS_CAPABILITY,
            language::DEFINITION_CAPABILITY,
            language::REFERENCES_CAPABILITY,
            language::RENAME_CAPABILITY,
        ]
        .map(str::to_owned)
        .into();
        if self.decorations {
            optional.push(language::DECORATIONS_CAPABILITY.to_owned());
        }
        let config = SessionConfig {
            required: vec![language::CAPABILITY.to_owned()],
            optional,
            ..SessionConfig::new(language::PURPOSE)
        };
        let session = self
            .registry
            .acquire(&self.key, || Session::start(&self.program, &config))?;
        let mut state = self.state();
        Ok(Arc::clone(state.session.get_or_insert(session)))
    }

    fn call<T: DeserializeOwned>(
        &self,
        session: &Session,
        method: &str,
        params: &impl serde::Serialize,
        options: CallOptions,
    ) -> Result<T, ExtensionError> {
        let params = serde_json::to_value(params).map_err(ExtensionError::Request)?;
        let value = session.call(method, params, options)?.wait()?;
        self.parse(value)
    }

    fn parse<T: DeserializeOwned>(&self, value: serde_json::Value) -> Result<T, ExtensionError> {
        serde_json::from_value(value).map_err(|error| {
            tracing::debug!(extension = %self.key.extension_id, %error, "invalid language tool answer");
            ExtensionError::InvalidResponse
        })
    }
}

fn checked(report: Report, text: &Rope) -> Result<Report, ExtensionError> {
    check_report(&report, text).map_err(|reason| {
        tracing::debug!(%reason, "rejected language tool report");
        ExtensionError::InvalidResponse
    })?;
    Ok(report)
}
