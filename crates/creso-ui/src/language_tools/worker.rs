//! One background queue per extension: messages reach the process in the order the UI sent
//! them. Reports come back to the UI as an [`Event`], also those the extension publishes on its
//! own; every other answer goes to whoever asked.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use creso_core::{DocumentId, Rope};
use creso_extension_api::language::{
    CompletionItem, FormatColorParams, Hover, Locations, Report, WorkspaceEdit,
};
use creso_extensions::ExtensionError;
use creso_extensions::language_tools::{
    Asked, CompletionRequest, DocumentInfo, FormatRequest, LanguageTools, Navigation,
    PositionRequest, Update,
};
use creso_extensions::session::Notification;
use creso_kit::{BackgroundExecutor, Task};

/// Work for an extension's queue.
pub(super) enum Command {
    Open {
        doc_id: DocumentId,
        document: u64,
        tool: String,
        info: DocumentInfo,
        revision: u64,
        text: Rope,
        visible: Option<Range<usize>>,
    },
    Change {
        doc_id: DocumentId,
        document: u64,
        update: Update,
    },
    Saved {
        doc_id: DocumentId,
        document: u64,
        revision: u64,
        path: String,
        text: Rope,
    },
    Close {
        document: u64,
    },
    /// The extension reported something without a request. Queued like everything else, so it
    /// is checked against the text the extension knew.
    Published(Notification),
    Hover {
        document: u64,
        revision: u64,
        offset: usize,
        reply: async_channel::Sender<Option<Hover>>,
    },
    /// Completions; skipped or cancelled once the UI drops the reply's receiver.
    Complete {
        request: CompletionRequest,
        text: Rope,
        reply: async_channel::Sender<Vec<CompletionItem>>,
    },
    /// A picked color: the literal's replacement, `None` when the tool does not recognize the
    /// literal, or why it failed.
    FormatColor {
        document: u64,
        revision: u64,
        params: FormatColorParams,
        reply: async_channel::Sender<Result<Option<String>, String>>,
    },
    /// Formatting: the new text, `None` when nothing changes, or why it failed.
    Format {
        request: Box<FormatRequest>,
        reply: async_channel::Sender<Result<Option<String>, String>>,
    },
    /// Definitions or references; skipped or cancelled once the UI drops the reply's receiver.
    /// `text` is the document at the request's revision.
    Locate {
        feature: Navigation,
        request: PositionRequest,
        text: Rope,
        reply: async_channel::Sender<Result<Option<Locations>, String>>,
    },
    /// Rename Symbol: the edits, `None` when there is nothing to rename, or why it failed.
    Rename {
        request: PositionRequest,
        new_name: String,
        reply: async_channel::Sender<Result<Option<WorkspaceEdit>, String>>,
    },
}

/// An answer for the UI.
pub(super) enum Event {
    /// Problems of `document` at `revision`. `published`: not the answer to a request, so it
    /// may be about a slightly older text.
    Report {
        published: bool,
        doc_id: DocumentId,
        document: u64,
        revision: u64,
        report: Report,
    },
    /// The extension cannot follow `document` any longer.
    Failed {
        doc_id: DocumentId,
        document: u64,
        error: String,
        /// The extension's process is no longer running.
        stopped: bool,
    },
}

/// Sends `commands` in order to `tools` until the UI drops the queue. Answers about the text are
/// waited for one after another; hovers, completions and other requests wait on their own, so a
/// slow one holds up nothing else.
pub(super) fn spawn(
    tools: Arc<LanguageTools>,
    commands: async_channel::Receiver<Command>,
    events: async_channel::Sender<Event>,
    executor: &BackgroundExecutor,
) -> Task<()> {
    let waiters = executor.clone();
    executor.spawn(async move {
        let mut open = HashMap::new();
        while let Ok(command) = commands.recv().await {
            let Some(command) = ask(&tools, command, &waiters) else {
                continue;
            };
            if let Some(event) = run(&tools, command, &mut open)
                && events.send(event).await.is_err()
            {
                break;
            }
        }
    })
}

/// Sends one command to the process and waits for its answer. Blocks. `open` maps the host ids of
/// the open documents to their editors.
fn run(
    tools: &LanguageTools,
    command: Command,
    open: &mut HashMap<u64, DocumentId>,
) -> Option<Event> {
    let (doc_id, document, revision, result) = match command {
        Command::Open {
            doc_id,
            document,
            tool,
            info,
            revision,
            text,
            visible,
        } => {
            open.insert(document, doc_id);
            let report = tools.open(document, &tool, &info, revision, &text, visible);
            (doc_id, document, revision, report)
        }
        Command::Change {
            doc_id,
            document,
            update,
        } => (
            doc_id,
            document,
            update.revision,
            tools.change(document, &update),
        ),
        Command::Saved {
            doc_id,
            document,
            revision,
            path,
            text,
        } => (
            doc_id,
            document,
            revision,
            tools.saved(document, revision, &path, &text),
        ),
        Command::Close { document } => {
            open.remove(&document);
            tools.close(document);
            return None;
        }
        Command::Published(notification) => {
            let published = tools.published(notification)?;
            return Some(Event::Report {
                published: true,
                doc_id: *open.get(&published.document)?,
                document: published.document,
                revision: published.revision,
                report: published.report,
            });
        }
        // Sent by `ask`.
        Command::Hover { .. }
        | Command::Complete { .. }
        | Command::FormatColor { .. }
        | Command::Format { .. }
        | Command::Locate { .. }
        | Command::Rename { .. } => return None,
    };
    Some(match result {
        Ok(report) => Event::Report {
            published: false,
            doc_id,
            document,
            revision,
            report,
        },
        Err(error) => Event::Failed {
            doc_id,
            document,
            error: error.to_string(),
            stopped: !tools.is_running(),
        },
    })
}

/// Sends a request that replies on its own channel; its answer is waited for on `executor`.
/// Returns other commands for [`run`].
fn ask(tools: &LanguageTools, command: Command, executor: &BackgroundExecutor) -> Option<Command> {
    match command {
        Command::Hover {
            document,
            revision,
            offset,
            reply,
        } => {
            let sent = tools.ask_hover(document, revision, offset);
            answer(sent, reply, executor, |result| {
                logged(result, "hover").flatten()
            });
        }
        Command::Complete {
            request,
            text,
            reply,
        } => {
            // The UI no longer waits: skip the request.
            if !reply.is_closed() {
                let sent = tools.ask_completions(&request, &text);
                answer(sent, reply, executor, |result| {
                    logged(result, "completion").unwrap_or_default()
                });
            }
        }
        Command::FormatColor {
            document,
            revision,
            params,
            reply,
        } => {
            let result = tools.format_color(document, revision, &params);
            let _ = reply.try_send(shown(result));
        }
        Command::Format { request, reply } => {
            if !reply.is_closed() {
                answer(tools.ask_format(&request), reply, executor, shown);
            }
        }
        Command::Locate {
            feature,
            request,
            text,
            reply,
        } => {
            if !reply.is_closed() {
                let sent = tools.ask_locations(feature, &request, &text);
                answer(sent, reply, executor, shown);
            }
        }
        Command::Rename {
            request,
            new_name,
            reply,
        } => {
            if !reply.is_closed() {
                let sent = tools.ask_rename(&request, &new_name);
                answer(sent, reply, executor, shown);
            }
        }
        other => return Some(other),
    }
    None
}

/// Waits on `executor` for the answer to a sent request and replies with what `finish` makes of
/// it. Cancels the request once the UI drops the reply's receiver.
fn answer<T: Send + 'static, R: Send + 'static>(
    sent: Result<Asked<T>, ExtensionError>,
    reply: async_channel::Sender<R>,
    executor: &BackgroundExecutor,
    finish: impl FnOnce(Result<T, ExtensionError>) -> R + Send + 'static,
) {
    match sent {
        Ok(asked) => executor
            .spawn(async move {
                let result = asked.wait_while(|| !reply.is_closed());
                let _ = reply.try_send(finish(result));
            })
            .detach(),
        Err(error) => {
            let _ = reply.try_send(finish(Err(error)));
        }
    }
}

/// An error as the UI shows it.
fn shown<T>(result: Result<T, ExtensionError>) -> Result<T, String> {
    result.map_err(|error| error.to_string())
}

/// The answer to a request whose failure is not shown.
fn logged<T>(result: Result<T, ExtensionError>, request: &str) -> Option<T> {
    result
        .inspect_err(|error| tracing::debug!(%error, request, "language tool request failed"))
        .ok()
}
