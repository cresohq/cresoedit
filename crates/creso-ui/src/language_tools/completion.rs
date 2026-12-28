//! Completions from language tools, merged into the editor's completion popup below the
//! built-in items.
//!
//! Free when unused: without a host the index is empty. With hosts, a request goes only
//! to tools that declare `completion` for the file. The popup waits at most
//! [`COMPLETION_BUDGET`]; a newer request drops the older one's reply, which cancels it in the
//! extension.

use std::cell::RefCell;
use std::collections::HashMap;
use std::future::Future;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use creso_core::{DocumentId, Rope, identifier_prefix, is_word_char};
use creso_extension_api::language::{CompleteParams, CompletionItem};
use creso_extensions::language_tools::{CompletionRequest, LanguageTools, cursor_line};
use creso_kit::base::input::CompletionInsertion;
use futures_util::StreamExt as _;
use futures_util::future::{Either, select};
use futures_util::stream::FuturesUnordered;
use lsp_types::{CompletionItem as MenuItem, CompletionItemKind};
use serde::{Deserialize, Serialize};

pub(crate) use creso_extensions::language_tools::COMPLETION_BUDGET;

use super::worker::Command;
use super::{WorkspaceCx, send_pending};
use crate::workspace::CresoWorkspace;

/// Key of the insertion data in a menu item from an extension.
const DATA_KEY: &str = "creso_extension_completion";

/// One tool that is asked.
#[derive(Clone)]
struct Target {
    host: Arc<LanguageTools>,
    extension: Arc<str>,
    commands: async_channel::Sender<Command>,
    tool: String,
}

/// The completion tools of one editor's file.
pub(crate) struct EditorAssist {
    language: &'static str,
    path: String,
    targets: Vec<Target>,
    triggers: Vec<String>,
}

/// A completion request prepared while the editor asks for completions.
pub(crate) struct Prepared {
    targets: Vec<Target>,
    params: CompleteParams,
    /// Start of the word before the cursor: the default range items replace.
    word_start: usize,
    text: Rope,
}

/// Answers on their way, in host order.
pub(crate) struct Pending {
    replies: Vec<(Arc<str>, async_channel::Receiver<Vec<CompletionItem>>)>,
    offset: usize,
    word_start: usize,
}

/// Completion tools per editor, shared with the editors' completion providers. The providers
/// read only this, never the workspace: they also run while the workspace is being updated (line
/// commands edit the text from a workspace action). Empty without hosts.
#[derive(Clone, Default)]
pub(crate) struct AssistIndex(Rc<RefCell<HashMap<DocumentId, Rc<EditorAssist>>>>);

impl AssistIndex {
    fn get(&self, doc_id: DocumentId) -> Option<Rc<EditorAssist>> {
        let map = self.0.borrow();
        if map.is_empty() {
            return None;
        }
        map.get(&doc_id).cloned()
    }

    /// Forgets every editor (the hosts changed).
    pub(super) fn clear(&self) {
        self.0.borrow_mut().clear();
    }
}

/// Looks up the completion tools for the file of `doc_id` again (opened, renamed, hosts
/// changed). Cheap; does nothing without hosts.
pub(super) fn refresh(ws: &CresoWorkspace, doc_id: DocumentId) {
    let state = &ws.extensions.language_tools;
    let assist = file_of(ws, doc_id).and_then(|(name, language, path)| {
        let targets: Vec<Target> = state
            .hosts
            .iter()
            .filter_map(|host| {
                let tool = host.tools.completion_tool(&name, language)?;
                Some(Target {
                    host: Arc::clone(&host.tools),
                    extension: Arc::clone(&host.name),
                    commands: host.commands.clone(),
                    tool: tool.id.clone(),
                })
            })
            .collect();
        let triggers = state
            .hosts
            .iter()
            .filter_map(|host| host.tools.completion_tool(&name, language))
            .flat_map(|tool| tool.trigger_characters.iter().cloned())
            .collect();
        (!targets.is_empty()).then(|| EditorAssist {
            language,
            path,
            targets,
            triggers,
        })
    });
    let mut map = state.assist.0.borrow_mut();
    match assist {
        Some(assist) => {
            map.insert(doc_id, Rc::new(assist));
        }
        None => {
            map.remove(&doc_id);
        }
    }
}

/// File name, language key and path of the editor of `doc_id`.
fn file_of(ws: &CresoWorkspace, doc_id: DocumentId) -> Option<(String, &'static str, String)> {
    let doc = ws.tabs.document(doc_id)?;
    let path = doc.path()?;
    let name = path
        .file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
    Some((
        name,
        doc.language().syntax_key(),
        path.to_string_lossy().into_owned(),
    ))
}

/// Whether typing `new_text` opens completions because a tool declares it as a trigger
/// character. Cheap; `false` without completion tools.
pub(crate) fn is_trigger(index: &AssistIndex, doc_id: DocumentId, new_text: &str) -> bool {
    new_text.chars().count() == 1
        && index
            .get(doc_id)
            .is_some_and(|assist| assist.triggers.iter().any(|t| t == new_text))
}

/// Prepares a request for the tools that complete the file of `doc_id`; `None` when no tool
/// does. `trigger` is the trigger character the user just typed, if any.
pub(crate) fn prepare(
    index: &AssistIndex,
    doc_id: DocumentId,
    text: &Rope,
    offset: usize,
    trigger: Option<String>,
) -> Option<Prepared> {
    let assist = index.get(doc_id)?;
    let (line_start, line) = cursor_line(text, offset);
    let offset = offset.min(text.len());
    let before = line.get(..offset.saturating_sub(line_start)).unwrap_or("");
    let word_start = offset - identifier_prefix(before, before.len()).len();
    Some(Prepared {
        targets: assist.targets.clone(),
        params: {
            let mut params = CompleteParams::new(
                String::new(),
                assist.path.clone(),
                assist.language,
                offset,
                text.len(),
                line_start,
                line,
            );
            params.trigger = trigger.filter(|trigger| !trigger.chars().all(is_word_char));
            params
        },
        word_start,
        text: text.clone(),
    })
}

impl Prepared {
    /// Sends the request to every tool. The tool that follows the document gets its waiting
    /// edits first, so the request carries the document's handle and current revision.
    pub(crate) fn send(
        self,
        ws: &mut CresoWorkspace,
        doc_id: DocumentId,
        cx: &WorkspaceCx<'_>,
    ) -> Pending {
        let mut attached: Option<(Arc<LanguageTools>, u64, u64)> = None;
        if let Some(slot) = ws.editors.get_mut(&doc_id) {
            let current = slot.state.read(cx).text().clone();
            if let Some(tools) = slot.language.as_mut() {
                let asked = self
                    .targets
                    .iter()
                    .any(|target| Arc::ptr_eq(&target.host, &tools.host));
                if asked && tools.has_pending() {
                    send_pending(tools, doc_id, current, cx);
                }
                attached = Some((
                    Arc::clone(&tools.host),
                    tools.document,
                    tools.diagnostics.revision(),
                ));
            }
        }
        let revision = attached.as_ref().map_or(0, |(_, _, revision)| *revision);
        let mut replies = Vec::with_capacity(self.targets.len());
        for target in self.targets {
            let document = attached
                .as_ref()
                .filter(|(host, _, _)| Arc::ptr_eq(host, &target.host))
                .map(|(_, document, _)| *document);
            let (reply, receiver) = async_channel::bounded(1);
            let request = CompletionRequest {
                document,
                revision,
                params: {
                    let mut params = self.params.clone();
                    params.tool = target.tool;
                    params
                },
            };
            let command = Command::Complete {
                request,
                text: self.text.clone(),
                reply,
            };
            if target.commands.try_send(command).is_ok() {
                replies.push((target.extension, receiver));
            }
        }
        Pending {
            replies,
            offset: self.params.offset,
            word_start: self.word_start,
        }
    }
}

impl Pending {
    /// Waits for the answers until `deadline` and turns them into menu items, in host order.
    pub(crate) async fn collect(self, deadline: impl Future<Output = ()>) -> Vec<MenuItem> {
        let (names, receivers): (Vec<_>, Vec<_>) = self.replies.into_iter().unzip();
        let answers = collect_until(receivers, deadline).await;
        names
            .iter()
            .zip(answers)
            .flat_map(|(name, items)| {
                items
                    .into_iter()
                    .flatten()
                    .map(|item| menu_item(item, name, self.offset, self.word_start))
            })
            .collect()
    }
}

/// The answers that arrive before `deadline`, by position; `None` for late or missing ones.
async fn collect_until<T>(
    receivers: Vec<async_channel::Receiver<T>>,
    deadline: impl Future<Output = ()>,
) -> Vec<Option<T>> {
    let mut answers: Vec<Option<T>> = receivers.iter().map(|_| None).collect();
    let mut pending: FuturesUnordered<_> = receivers
        .into_iter()
        .enumerate()
        .map(|(index, receiver)| async move { (index, receiver.recv().await.ok()) })
        .collect();
    let mut deadline = std::pin::pin!(deadline);
    // Ends when every reply arrived or closed, or at the deadline.
    while let Either::Left((Some((index, answer)), _)) =
        select(pending.next(), deadline.as_mut()).await
    {
        if let Some(slot) = answers.get_mut(index) {
            *slot = answer;
        }
    }
    answers
}

/// Where an extension item goes, kept in the menu item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
struct Placement {
    /// Replaced range at the request.
    start: usize,
    end: usize,
    /// Cursor offset of the request.
    offset: usize,
    /// Cursor position in the inserted text.
    cursor: usize,
}

/// A menu item for an extension item.
fn menu_item(item: CompletionItem, extension: &str, offset: usize, word_start: usize) -> MenuItem {
    let text = item.text().to_owned();
    let range = item.replace.clone().unwrap_or(word_start..offset);
    let placement = Placement {
        start: range.start,
        end: range.end,
        offset,
        cursor: item.cursor.unwrap_or(text.len()),
    };
    MenuItem {
        detail: Some(item.detail.unwrap_or_else(|| extension.to_owned())),
        label: item.label,
        kind: Some(CompletionItemKind::TEXT),
        insert_text: Some(text),
        data: serde_json::to_value(placement)
            .ok()
            .map(|value| serde_json::json!({ DATA_KEY: value })),
        ..MenuItem::default()
    }
}

/// Built-in items first, then the extensions' items whose labels are new.
pub(crate) fn merge(mut items: Vec<MenuItem>, extension: Vec<MenuItem>) -> Vec<MenuItem> {
    let mut seen: std::collections::HashSet<String> =
        items.iter().map(|item| item.label.clone()).collect();
    items.extend(
        extension
            .into_iter()
            .filter(|item| seen.insert(item.label.clone())),
    );
    items
}

/// The insertion for an accepted extension item; `None` for other items. `fallback` is the
/// range the popup would replace; it ends at the cursor, which may have moved since the request
/// when the user kept typing in the word.
pub(crate) fn insertion(item: &MenuItem, fallback: &Range<usize>) -> Option<CompletionInsertion> {
    let data = item.data.as_ref()?.get(DATA_KEY)?;
    let placement: Placement = serde_json::from_value(data.clone()).ok()?;
    let text = item.insert_text.clone()?;
    let cursor = fallback.end;
    // Text typed after the request extends the replaced range; deleted text shrinks it.
    let end = if cursor >= placement.offset {
        placement.end + (cursor - placement.offset)
    } else {
        placement.end.saturating_sub(placement.offset - cursor)
    };
    if placement.start > end || placement.start > cursor {
        return None;
    }
    let caret = placement.start + placement.cursor.min(text.len());
    Some(CompletionInsertion {
        text,
        range: Some(placement.start..end),
        selections: std::iter::once(caret..caret).collect(),
    })
}

/// The completed range without characters before the word, for built-in items in an editor
/// where a trigger character opened the popup (the popup then completes from that character).
pub(crate) fn word_range(text: &Rope, fallback: &Range<usize>) -> Range<usize> {
    if fallback.start >= fallback.end || fallback.end > text.len() {
        return fallback.clone();
    }
    let typed = text.slice(fallback.clone()).to_string();
    let word = identifier_prefix(&typed, typed.len());
    fallback.end - word.len()..fallback.end
}

#[cfg(test)]
mod tests;
