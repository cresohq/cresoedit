//! Language tools from extensions: problems drawn in the editor, hover text, quick fixes, the
//! Problems list, and color swatches from color tools (see [`colors`]).
//!
//! Free when unused: without an enabled extension that declares `[[language_tools]]`, or with
//! Settings → Editor → Extension language tools off, there are no hosts, no editor state, no
//! timers and no snapshots. With one, only editors whose file matches a tool keep state; an edit
//! there moves the problems and queues a range, and at most one message per document and
//! [`INTERVAL`](creso_extensions::language_tools::INTERVAL) goes to the extension off the UI
//! thread.

mod attachments;
pub(crate) mod colors;
pub(crate) mod completion;
pub(crate) mod decorations;
mod editor_tools;
pub(crate) mod fixes;
pub(crate) mod formatting;
mod hosts;
pub(crate) mod hover;
pub(crate) mod navigation;
pub(crate) mod problems;
pub(crate) mod problems_view;
mod worker;

use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use creso_core::{Document, DocumentId};
use creso_extensions::addons::NativeExtension;
use creso_extensions::language_tools::{DocumentInfo, LanguageTools};
use gpui_kit::component::input::{InputEditsEvent, Rope};
use gpui_kit::{App, Context, Task};

pub(crate) use self::editor_tools::EditorTools;
use self::editor_tools::{Attach, visible_bytes};
use self::worker::{Command, Event};
use crate::workspace::CresoWorkspace;

type WorkspaceCx<'a> = Context<'a, CresoWorkspace>;

/// One extension with language tools in this window.
struct Host {
    name: Arc<str>,
    tools: Arc<LanguageTools>,
    runtime: Arc<NativeExtension>,
    commands: async_channel::Sender<Command>,
    _worker: Task<()>,
}

/// Language tool hosts of a window. Empty unless an enabled extension declares tools.
#[derive(Default)]
pub(crate) struct LanguageToolsState {
    hosts: Vec<Host>,
    events_loop: Option<Task<()>>,
    next_document: u64,
    /// Completion tools per editor, read by the completion providers.
    assist: completion::AssistIndex,
}

impl LanguageToolsState {
    /// The completion tools per editor, for a new editor's completion provider.
    pub(crate) fn assist_index(&self) -> completion::AssistIndex {
        self.assist.clone()
    }

    /// Whether any extension provides language tools here.
    pub(crate) const fn is_active(&self) -> bool {
        !self.hosts.is_empty()
    }
}

/// Enabled extensions that declare language tools, unless the setting is off.
fn declared(ws: &CresoWorkspace) -> Vec<(String, String, Arc<NativeExtension>)> {
    if ws.config.extension_language_tools {
        ws.extensions.language_tool_extensions()
    } else {
        Vec::new()
    }
}

/// Replaces the hosts after the add-on inventory or the setting changed, and attaches every
/// open editor whose file matches. Starts no process until such a file is open. When only
/// Settings → Editor → Extension decorations changed, opens just the documents of the hosts with a
/// decorating tool again (see [`hosts`]).
pub(crate) fn rebuild(ws: &mut CresoWorkspace, cx: &mut WorkspaceCx<'_>) {
    let declared = declared(ws);
    let state = &ws.extensions.language_tools;
    let same_extensions = declared.len() == state.hosts.len()
        && declared
            .iter()
            .zip(&state.hosts)
            .all(|((_, _, runtime), host)| Arc::ptr_eq(runtime, &host.runtime));
    if same_extensions {
        hosts::apply_decorations_setting(ws, cx);
        return;
    }
    detach_all(ws, cx);
    let sessions = Arc::clone(&ws.extensions.sessions);
    let state = &mut ws.extensions.language_tools;
    for host in state.hosts.drain(..) {
        // The session lives on while another part of the extension uses it. After a crash the
        // tools may start again.
        host.tools.stop();
        sessions.forget_failures(host.tools.extension_id());
    }
    state.events_loop = None;
    state.assist.clear();
    if declared.is_empty() {
        return;
    }
    let (events, receiver) = async_channel::unbounded::<Event>();
    for (id, name, runtime) in declared {
        if let Some(host) = hosts::start(ws, &id, &name, runtime, &events, cx) {
            ws.extensions.language_tools.hosts.push(host);
        }
    }
    // The loop ends when the last host is gone.
    drop(events);
    let state = &mut ws.extensions.language_tools;
    state.events_loop = Some(cx.spawn(async move |this, cx| {
        while let Ok(event) = receiver.recv().await {
            if this.update(cx, |ws, cx| on_event(ws, event, cx)).is_err() {
                break;
            }
        }
    }));
    let ids: Vec<DocumentId> = ws.editors.keys().copied().collect();
    for doc_id in ids {
        attach(ws, doc_id, cx);
    }
}

/// Starts following the editor of `doc_id` when tools handle its file: the first problem tool
/// and the first color tool. Cheap otherwise.
pub(crate) fn attach(ws: &mut CresoWorkspace, doc_id: DocumentId, cx: &mut WorkspaceCx<'_>) {
    if ws.extensions.language_tools.hosts.is_empty() {
        return;
    }
    completion::refresh(ws, doc_id);
    attach_tool(ws, doc_id, false, cx);
    attach_tool(ws, doc_id, true, cx);
}

/// Starts following the editor of `doc_id` with the first matching problem tool, or with the
/// first matching color tool when `colors` is set and the color allowlist allows the file.
fn attach_tool(
    ws: &mut CresoWorkspace,
    doc_id: DocumentId,
    colors: bool,
    cx: &mut WorkspaceCx<'_>,
) {
    let state = &mut ws.extensions.language_tools;
    let (Some(slot), Some(doc)) = (ws.editors.get_mut(&doc_id), ws.tabs.document(doc_id)) else {
        return;
    };
    let attached = if colors {
        &slot.color_tools
    } else {
        &slot.language
    };
    let Some(path) = doc.path().filter(|_| attached.is_none()) else {
        return;
    };
    if colors && !ws.config.color_picker_enabled_for_path(Some(path)) {
        return;
    }
    let name = path
        .file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
    let language = doc.language().syntax_key();
    let Some((host, found)) = state.hosts.iter().find_map(|host| {
        if colors {
            host.tools.color_tool_for(&name, language)
        } else {
            host.tools.tool_for(&name, language)
        }
        .map(|found| (host, found))
    }) else {
        return;
    };
    let editor = slot.state.read(cx);
    let text = editor.text().clone();
    // The color tool shows no swatches above `MAX_COLOR_PREVIEW_BYTES` but follows the file up to
    // the full-text limit, so swatches come back when it shrinks.
    if colors && text.len() > creso_extensions::language_tools::MAX_FULL_TEXT {
        return;
    }
    let visible = visible_bytes(editor);
    state.next_document = state.next_document.wrapping_add(1);
    let document = state.next_document;
    let info = document_info(path, language, ws.explorer.root_path());
    let mut tools = EditorTools::new(
        Attach {
            document,
            host: Arc::clone(&host.tools),
            extension: Arc::clone(&host.name),
            commands: host.commands.clone(),
            scope: found.scope,
            length: text.len(),
            tool: found.tool.clone(),
            colors,
        },
        &slot.state,
        cx,
    );
    let decorates = host.tools.decorations_enabled()
        && host
            .tools
            .tools()
            .iter()
            .any(|tool| tool.id == found.tool && tool.decorations);
    if decorates {
        tools.decorations = Some(decorations::EditorDecorations::new(
            host.tools.extension_id(),
            &slot.state,
            text.clone(),
            cx,
        ));
    }
    if !colors {
        tools.fixes = Some(fixes::install_provider(
            &slot.state,
            doc_id,
            cx.weak_entity(),
            cx,
        ));
    }
    if found.scope == creso_extension_api::language::TextScope::Visible {
        tools.visible.clone_from(&visible);
        tools.scroll = Some(cx.observe(&slot.state, move |ws, _, cx| {
            on_editor_notify(ws, doc_id, cx);
        }));
    }
    tools.send(Command::Open {
        doc_id,
        document,
        tool: found.tool,
        info,
        revision: tools.diagnostics.revision(),
        text,
        visible,
    });
    tools.opened(cx.background_executor().now());
    if colors {
        slot.color_tools = Some(tools);
    } else {
        slot.language = Some(tools);
    }
}

/// What an extension learns about a file when it opens.
fn document_info(path: &Path, language: &str, project: Option<&Path>) -> DocumentInfo {
    DocumentInfo {
        path: path.to_string_lossy().into_owned(),
        language: language.to_owned(),
        project: project.map(|root| root.to_string_lossy().into_owned()),
    }
}

/// The file of `doc_id` got a new path (Save As, rename): match the tools again.
pub(crate) fn path_changed(ws: &mut CresoWorkspace, doc_id: DocumentId, cx: &mut WorkspaceCx<'_>) {
    if ws.extensions.language_tools.is_active() {
        detach(ws, doc_id, cx);
        attach(ws, doc_id, cx);
    }
}

/// Stops following every editor; their files close in the extension.
fn detach_all(ws: &mut CresoWorkspace, cx: &mut App) {
    for slot in ws.editors.values_mut() {
        attachments::detach_where(slot, |_| true, cx);
    }
}

/// Stops following every editor served by `host`.
fn detach_host(ws: &mut CresoWorkspace, host: &Arc<LanguageTools>, cx: &mut App) {
    for slot in ws.editors.values_mut() {
        attachments::detach_where(slot, |tools| Arc::ptr_eq(&tools.host, host), cx);
    }
}

/// Stops following one editor that stays open.
fn detach(ws: &mut CresoWorkspace, doc_id: DocumentId, cx: &mut App) {
    if let Some(slot) = ws.editors.get_mut(&doc_id) {
        attachments::detach_where(slot, |_| true, cx);
    }
}

/// Follows a batch of edits of the editor of `doc_id`. A no-op for editors without a tool.
pub(crate) fn follow_edits(
    ws: &mut CresoWorkspace,
    doc_id: DocumentId,
    event: &InputEditsEvent,
    cx: &WorkspaceCx<'_>,
) {
    let Some(slot) = ws.editors.get_mut(&doc_id) else {
        return;
    };
    let now = cx.background_executor().now();
    for tools in attachments::all_mut(slot) {
        if let Some(due) = tools.follow(event.edits(), now) {
            schedule(tools, doc_id, due, cx);
        }
    }
}

/// The text of `doc_id` was replaced without edit events, for example by a reload from disk.
pub(crate) fn text_replaced(ws: &mut CresoWorkspace, doc_id: DocumentId, cx: &mut WorkspaceCx<'_>) {
    let Some(slot) = ws.editors.get_mut(&doc_id) else {
        return;
    };
    let text = slot.state.read(cx).text().clone();
    let editor = slot.state.clone();
    let mut colors_cleared = false;
    let now = cx.background_executor().now();
    for tools in attachments::all_mut(slot) {
        colors_cleared |= tools.is_color_tool() && !tools.colors.is_empty();
        let due = tools.replaced(&text, now);
        tools.redraw(cx);
        if let Some(decorations) = tools.decorations.as_mut() {
            decorations.redraw(&editor, cx);
        }
        if let Some(due) = due {
            schedule(tools, doc_id, due, cx);
        }
    }
    if colors_cleared {
        cx.notify();
    }
}

/// Tells the tool of `doc_id` that the file was saved. While a message is scheduled, the save
/// follows it, so the extension still gets at most one message per document and interval.
pub(crate) fn saved(ws: &mut CresoWorkspace, doc_id: DocumentId, path: &std::path::Path, cx: &App) {
    let Some(slot) = ws.editors.get_mut(&doc_id) else {
        return;
    };
    let text = slot.state.read(cx).text().clone();
    for tools in attachments::all_mut(slot) {
        tools.saved = Some(path.to_string_lossy().into_owned());
        if tools.flush.is_none() {
            send_pending(tools, doc_id, text.clone(), cx);
        }
    }
}

/// Sends the waiting edits, then a waiting save.
///
/// Messages are spaced by the executor's clock, the one their timer runs on: a test that moves
/// that clock then sends the same messages on a fast and on a slow machine.
fn send_pending(tools: &mut EditorTools, doc_id: DocumentId, text: Rope, cx: &App) {
    if let Some(update) = tools.take(text.clone(), cx.background_executor().now()) {
        tools.send(Command::Change {
            doc_id,
            document: tools.document,
            update,
        });
    }
    if let Some(path) = tools.saved.take() {
        tools.send(Command::Saved {
            doc_id,
            document: tools.document,
            revision: tools.diagnostics.revision(),
            path,
            text,
        });
    }
}

/// Sends the waiting edits of `doc_id` at `due`.
fn schedule(tools: &mut EditorTools, doc_id: DocumentId, due: Instant, cx: &WorkspaceCx<'_>) {
    let document = tools.document;
    let delay = due.saturating_duration_since(cx.background_executor().now());
    tools.flush = Some(cx.spawn(async move |this, cx| {
        cx.background_executor().timer(delay).await;
        let _ = this.update(cx, |ws, cx| {
            let Some(slot) = ws.editors.get_mut(&doc_id) else {
                return;
            };
            let text = slot.state.read(cx).text().clone();
            if let Some(tools) = attachments::find_mut(slot, document) {
                send_pending(tools, doc_id, text, cx);
            }
        });
    }));
}

/// A visible-range tool's editor changed: send the new visible lines when they moved.
fn on_editor_notify(ws: &mut CresoWorkspace, doc_id: DocumentId, cx: &WorkspaceCx<'_>) {
    let Some(slot) = ws.editors.get_mut(&doc_id) else {
        return;
    };
    let Some(visible) = visible_bytes(slot.state.read(cx)) else {
        return;
    };
    let now = cx.background_executor().now();
    for tools in attachments::all_mut(slot) {
        if let Some(due) = tools.scrolled(visible.clone(), now) {
            schedule(tools, doc_id, due, cx);
        }
    }
}

fn on_event(ws: &mut CresoWorkspace, event: Event, cx: &mut WorkspaceCx<'_>) {
    match event {
        Event::Report {
            published,
            doc_id,
            document,
            revision,
            mut report,
        } => {
            let config = &ws.config;
            let Some(slot) = ws.editors.get_mut(&doc_id) else {
                return;
            };
            let editor = slot.state.clone();
            let Some(tools) = attachments::find_mut(slot, document) else {
                return;
            };
            let sets = report.decorations.take();
            if revision == tools.diagnostics.revision()
                && let (Some(sets), Some(decorations)) = (sets, tools.decorations.as_mut())
            {
                let extension = decorations.extension_id().to_owned();
                if decorations.accept(sets, |set| {
                    config.extension_decorations_hidden(&extension, set)
                }) {
                    decorations.redraw(&editor, cx);
                }
            }
            if !tools.accept(revision, report, published) {
                return;
            }
            if tools.is_color_tool() {
                // Swatches and the status bar's color entry are drawn by the workspace.
                cx.notify();
            } else {
                tools.redraw(cx);
                problems::refresh(ws, cx);
            }
        }
        Event::Failed {
            doc_id,
            document,
            error,
            stopped,
        } => {
            let Some(slot) = ws.editors.get_mut(&doc_id) else {
                return;
            };
            let Some(host) =
                attachments::find_mut(slot, document).map(|tools| Arc::clone(&tools.host))
            else {
                return;
            };
            tracing::warn!(%error, stopped, "language tool stopped following a file");
            if stopped {
                // The process is gone: none of its problems or fixes are current any longer.
                detach_host(ws, &host, cx);
            } else {
                attachments::detach_where(slot, |tools| tools.document == document, cx);
            }
            problems::refresh(ws, cx);
            cx.notify();
        }
    }
}

/// The document of an editor, for the Problems list and quick fixes.
pub(crate) fn document_path(ws: &CresoWorkspace, doc_id: DocumentId) -> Option<std::path::PathBuf> {
    ws.tabs
        .document(doc_id)
        .and_then(Document::path)
        .map(std::path::Path::to_path_buf)
}

/// The Problems list and quick fix actions of the workspace root.
pub(crate) fn with_actions(root: gpui_kit::Div, cx: &WorkspaceCx<'_>) -> gpui_kit::Div {
    use gpui_kit::InteractiveElement as _;
    root.on_action(cx.listener(problems::on_show_problems))
        .on_action(cx.listener(fixes::on_apply_fix))
        .on_action(cx.listener(navigation::on_find_references))
        .on_action(cx.listener(navigation::on_rename_symbol))
}

/// Turns the feature on or off from Settings.
pub(crate) fn toggle_setting(ws: &mut CresoWorkspace, cx: &mut WorkspaceCx<'_>) {
    ws.config.extension_language_tools = !ws.config.extension_language_tools;
    rebuild(ws, cx);
    ws.persist_config_async(cx);
    ws.set_info(if ws.config.extension_language_tools {
        tr!("language_tools.language_tools.extension_language_tools_on")
    } else {
        tr!("language_tools.language_tools.extension_language_tools_off")
    });
    cx.notify();
}

#[cfg(test)]
pub(crate) mod perf;
