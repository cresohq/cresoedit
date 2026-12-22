//! Language tools of session extensions: linters and color tools that follow matching files.
//!
//! Linters and similar tools (`language.diagnostics`) report problems; color tools
//! (`language.colors`) report color literals.
//!
//! [`LanguageTools`] runs per window and extension. Opening the first matching document starts
//! (or joins) the package's session; every open document holds a handle; closing the last one or
//! [`LanguageTools::stop`] lets go of the session. Matching is cheap and safe on the UI thread.
//! Every other call talks to the process: run them on a background executor, one at a time per
//! extension so the messages keep their order. The `ask_…` methods only send, so their answers
//! can be awaited elsewhere ([`Asked`]); all others block.

mod asked;
mod assist;
mod changes;
mod colors;
mod contribution;
mod decorations;
mod diagnostics;
mod navigation;
mod publish;
mod throttle;

use std::collections::{HashMap, VecDeque};
use std::ops::Range;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use creso_core::Rope;
use creso_extension_api::language::assist::COMPLETION_BUDGET_MS;
use creso_extension_api::language::{
    self, CompleteParams, CompletionItem, Completions, FormatColorParams, FormatParams, Formatted,
    FormattedColor, Hover, HoverParams, OpenedParams, Report, SavedParams, TextScope, method,
};
use serde::de::DeserializeOwned;

pub use self::asked::Asked;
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
pub use self::publish::Published;
pub use self::throttle::{INTERVAL, Throttle};
use crate::ExtensionError;
use crate::session::{
    CallOptions, Handle, NotifySink, ResourceHandle, Session, SessionKey, SessionProgram,
    SessionRegistry,
};

pub use creso_extension_api::language::{ColorDecoration, Diagnostic, Fix, Severity};

/// Time allowed for an extension to answer about a change.
const REPORT_DEADLINE: Duration = Duration::from_secs(30);
/// Earlier texts of a document that a published report may still be about.
const MAX_EARLIER: usize = 16;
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
    /// Folder of the open project, in the same form as `path`.
    pub project: Option<String>,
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
    /// Whether the host draws decorations (Settings → Editor).
    decorations: AtomicBool,
    state: Mutex<State>,
}

#[derive(Debug, Default)]
struct State {
    /// Decoration sets the user turned off, sent with every opened document.
    hidden_decorations: Vec<String>,
    documents: HashMap<u64, OpenDocument>,
    /// A completion or formatting request without an open document started the session: it
    /// keeps running after the last document closes, until [`LanguageTools::stop`].
    kept: Option<Arc<Session>>,
    /// Receives what the extension reports on its own.
    sink: Option<NotifySink>,
}

impl State {
    /// The running session of these tools, if any.
    fn session(&self) -> Option<&Arc<Session>> {
        self.documents
            .values()
            .map(|open| &open.session)
            .chain(&self.kept)
            .find(|session| session.is_running())
    }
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
    /// The session that knows `handle`.
    session: Arc<Session>,
    handle: ResourceHandle,
    /// Newest text the extension received, to check what it reports later. A cheap copy.
    text: Rope,
    revision: u64,
    /// The texts before it, newest last, for reports that crossed an edit. Kept only for
    /// extensions that report on their own.
    earlier: VecDeque<(u64, Rope)>,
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
            key: SessionKey::package(window, extension_id),
            program,
            tools: tools.to_vec(),
            registry,
            decorations: AtomicBool::new(false),
            state: Mutex::new(State::default()),
        })
    }

    /// Says whether the host draws editor decorations. Off by default; documents opened from
    /// now on tell the extension.
    pub fn set_decorations(&self, enabled: bool) {
        self.decorations.store(enabled, Ordering::Relaxed);
    }

    /// Whether the host draws editor decorations.
    pub fn decorations_enabled(&self) -> bool {
        self.decorations.load(Ordering::Relaxed)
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
        self.state().session().is_some()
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
        let decorations = self.decorations_enabled();
        let params = OpenedParams {
            tool: tool.to_owned(),
            path: info.path.clone(),
            project: info.project.clone(),
            language: info.language.clone(),
            length: text.len(),
            text: full.then(|| text.to_string()),
            visible: (!full).then(|| excerpt(text, visible)),
            decorations,
            hidden_decorations: if decorations {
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
                session: Arc::clone(&session),
                handle,
                text: text.clone(),
                revision,
                earlier: VecDeque::new(),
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
        // Stored before sending: a report about this text may arrive before the answer.
        self.received(document, update.revision, &update.text);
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
        self.received(document, revision, text);
        self.call::<Report>(&session, method::SAVED, &params, options)
            .and_then(|report| checked(report, text))
    }

    /// Asks for hover text at `offset`. `None` when the extension has none or does not answer
    /// hovers. The answer takes at most a few seconds.
    ///
    /// # Errors
    /// Fails when the document is not open or the session stopped.
    pub fn ask_hover(
        &self,
        document: u64,
        revision: u64,
        offset: usize,
    ) -> Result<Asked<Option<Hover>>, ExtensionError> {
        let (session, handle, _) = self.document(document)?;
        if !session.supports(language::HOVER_CAPABILITY) {
            return Ok(Asked::ready(None));
        }
        let options = CallOptions {
            deadline: HOVER_DEADLINE,
            handle: Some(handle),
            revision: Some(revision),
        };
        self.ask(
            &session,
            method::HOVER,
            &HoverParams { offset },
            options,
            |hover: Option<Hover>| {
                hover.as_ref().map_or(Ok(()), Hover::validate)?;
                Ok(hover)
            },
        )
    }

    /// Asks for completions; the answer takes at most [`COMPLETION_BUDGET`]. `text` is the
    /// document at the request's revision. Starts the session when needed, which blocks. An
    /// empty list when the extension did not negotiate completion.
    ///
    /// # Errors
    /// Fails when the session cannot start or stopped.
    pub fn ask_completions(
        &self,
        request: &CompletionRequest,
        text: &Rope,
    ) -> Result<Asked<Vec<CompletionItem>>, ExtensionError> {
        let (session, handle) = self.target(request.document)?;
        if !session.supports(language::COMPLETION_CAPABILITY) {
            return Ok(Asked::ready(Vec::new()));
        }
        let options = CallOptions {
            deadline: COMPLETION_BUDGET,
            handle,
            revision: Some(request.revision),
        };
        let (offset, text) = (request.params.offset, text.clone());
        self.ask(
            &session,
            method::COMPLETE,
            &request.params,
            options,
            move |answer: Option<Completions>| completion_items(answer, offset, &text),
        )
    }

    /// Asks the extension to format `request.params.text`. The answer is the new text, or
    /// `None` when nothing changes. Starts the session when needed, which blocks.
    ///
    /// # Errors
    /// Fails when the session cannot start or stopped, the extension does not format or the
    /// text is too large.
    pub fn ask_format(
        &self,
        request: &FormatRequest,
    ) -> Result<Asked<Option<String>>, ExtensionError> {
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
        let text = request.params.text.clone();
        self.ask(
            &session,
            method::FORMAT,
            &request.params,
            options,
            move |answer: Option<Formatted>| formatted_text(&text, answer),
        )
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
    ) -> Result<(Arc<Session>, Option<Handle>), ExtensionError> {
        if let Some((session, handle, _)) =
            document.and_then(|document| self.document(document).ok())
        {
            return Ok((session, Some(handle)));
        }
        let session = self.session()?;
        let replaced = self.state().kept.replace(Arc::clone(&session));
        drop(replaced);
        Ok((session, None))
    }

    /// Whether the session negotiated hover answers.
    pub fn answers_hover(&self) -> bool {
        self.state()
            .session()
            .is_some_and(|session| session.supports(language::HOVER_CAPABILITY))
    }

    /// Tells the extension that `document` closed and releases its handle. Closing the last
    /// document lets go of the session. Blocks until the extension answers, at most a few seconds.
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

    /// Forgets every document and lets go of the session, for example when the feature is
    /// turned off. The process ends unless another part of the extension uses it.
    pub fn stop(&self) {
        let (kept, documents) = {
            let mut state = self.state();
            // A start that is still running must not replace the sink of newer tools.
            state.sink = None;
            (state.kept.take(), std::mem::take(&mut state.documents))
        };
        // Dropped outside the lock: the last owner closes the process in the background.
        drop(documents);
        drop(kept);
    }

    /// Remembers the newest text the extension knows of `document`.
    fn received(&self, document: u64, revision: u64, text: &Rope) {
        if let Some(open) = self.state().documents.get_mut(&document) {
            let before = std::mem::replace(&mut open.revision, revision);
            let text = std::mem::replace(&mut open.text, text.clone());
            if before != revision && open.session.supports(language::PUBLISH_CAPABILITY) {
                if open.earlier.len() == MAX_EARLIER {
                    open.earlier.pop_front();
                }
                open.earlier.push_back((before, text));
            }
        }
    }

    fn forget(&self, document: u64) {
        let released = self.state().documents.remove(&document);
        // Dropped outside the lock: the last owner closes the process in the background.
        drop(released);
    }

    fn document(&self, document: u64) -> Result<(Arc<Session>, Handle, TextScope), ExtensionError> {
        let state = self.state();
        let open = state
            .documents
            .get(&document)
            .ok_or_else(|| ExtensionError::Provider("The document is not open".into()))?;
        Ok((Arc::clone(&open.session), open.handle.handle(), open.scope))
    }

    /// The package's running session, started when needed.
    fn session(&self) -> Result<Arc<Session>, ExtensionError> {
        let session = self
            .registry
            .package(&self.key, &self.program, language::CAPABILITY)?;
        // Set under the lock, so [`Self::stop`] cannot run in between.
        if let Some(sink) = &self.state().sink {
            session.on_notify(sink.clone());
        }
        Ok(session)
    }

    /// Sends a request. `finish` checks the answer and names the broken rule.
    fn ask<A: DeserializeOwned, T>(
        &self,
        session: &Session,
        method: &'static str,
        params: &impl serde::Serialize,
        options: CallOptions,
        finish: impl FnOnce(A) -> Result<T, &'static str> + Send + 'static,
    ) -> Result<Asked<T>, ExtensionError> {
        let params = serde_json::to_value(params).map_err(ExtensionError::Request)?;
        let call = session.call(method, params, options)?;
        let extension = self.key.extension_id.clone();
        Ok(Asked::sent(call, move |value| {
            let result = serde_json::from_value(value)
                .map_err(|error| error.to_string())
                .and_then(|answer| finish(answer).map_err(str::to_owned));
            result.map_err(|reason| {
                tracing::debug!(%extension, method, %reason, "rejected a language tool answer");
                ExtensionError::InvalidResponse
            })
        }))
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
