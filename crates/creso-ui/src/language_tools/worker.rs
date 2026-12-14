//! One background queue per extension: messages reach the process in the order the UI sent
//! them, and every answer comes back to the UI as an [`Event`].

use std::ops::Range;
use std::sync::Arc;

use creso_core::{DocumentId, Rope};
use creso_extension_api::language::{CompletionItem, Hover, Report};
use creso_extensions::language_tools::{
    CompletionRequest, DocumentInfo, FormatRequest, LanguageTools, Update,
};
use gpui_kit::{BackgroundExecutor, Task};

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
    /// Formatting: the new text, `None` when nothing changes, or why it failed.
    Format {
        request: Box<FormatRequest>,
        reply: async_channel::Sender<Result<Option<String>, String>>,
    },
}

/// An answer for the UI.
pub(super) enum Event {
    /// Problems of `document` at `revision`.
    Report {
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

/// Runs `commands` one after another against `tools` until the UI drops the queue.
pub(super) fn spawn(
    tools: Arc<LanguageTools>,
    commands: async_channel::Receiver<Command>,
    events: async_channel::Sender<Event>,
    executor: &BackgroundExecutor,
) -> Task<()> {
    executor.spawn(async move {
        while let Ok(command) = commands.recv().await {
            if let Some(event) = run(&tools, command)
                && events.send(event).await.is_err()
            {
                break;
            }
        }
    })
}

/// Sends one command to the process and waits for its answer. Blocks.
fn run(tools: &LanguageTools, command: Command) -> Option<Event> {
    let (doc_id, document, revision, result) = match command {
        Command::Open {
            doc_id,
            document,
            tool,
            info,
            revision,
            text,
            visible,
        } => (
            doc_id,
            document,
            revision,
            tools.open(document, &tool, &info, revision, &text, visible),
        ),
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
            tools.close(document);
            return None;
        }
        Command::Hover {
            document,
            revision,
            offset,
            reply,
        } => {
            let hover = tools
                .hover(document, revision, offset)
                .inspect_err(|error| tracing::debug!(%error, "language tool hover failed"))
                .ok()
                .flatten();
            let _ = reply.try_send(hover);
            return None;
        }
        Command::Complete {
            request,
            text,
            reply,
        } => {
            if !reply.is_closed() {
                let items = tools
                    .complete(&request, &text, || !reply.is_closed())
                    .inspect_err(|error| tracing::debug!(%error, "language tool completion failed"))
                    .unwrap_or_default();
                let _ = reply.try_send(items);
            }
            return None;
        }
        Command::Format { request, reply } => {
            // The UI gave up waiting (timeout): skip the request.
            if !reply.is_closed() {
                let result = tools.format(&request).map_err(|error| error.to_string());
                let _ = reply.try_send(result);
            }
            return None;
        }
    };
    Some(match result {
        Ok(report) => Event::Report {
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
