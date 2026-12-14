//! Go to Definition from language tools (F12, ⌘-click, ⌘-hover). The tool that follows the
//! file is asked first; no answer, an empty one, an error, or no answer within
//! [`DEFINITION_BUDGET`] fall back to CresoEdit's symbol index without a message.
//!
//! ⌘-hover asks for definitions on mouse moves. The request waits [`HOVER_DELAY`] first, so a
//! moving pointer (which drops the task) sends nothing, and the answer is cached per document,
//! revision and symbol, so each hovered position is asked once per revision.

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::pin::pin;
use std::rc::Rc;
use std::str::FromStr as _;
use std::time::Duration;

use creso_core::DocumentId;
use creso_extension_api::language::{Location, Locations};
use creso_extensions::language_tools::{DEFINITION_BUDGET, Navigation};
use creso_projects::{DefinitionTarget, SymbolKind};
use futures_util::future::{Either, select};
use gpui_kit::component::input::{Rope, RopeExt as _};
use gpui_kit::{App, AsyncApp, Result, SharedString, Task, WeakEntity};
use lsp_types::{LocationLink, Position, Range as LspRange, Uri};

use super::text::{self, FileText, LineIndex};
use super::{LocateReply, send_locate};
use crate::workspace::CresoWorkspace;

/// How long ⌘-hover waits on one position before it asks the extension.
pub(crate) const HOVER_DELAY: Duration = Duration::from_millis(80);
/// Most definitions shown in the picker.
const MAX_TARGETS: usize = 100;
/// Answers kept per editor.
const CACHE_SIZE: usize = 16;

/// How waiting for the extension ended.
#[derive(Debug)]
pub(crate) enum Waited {
    /// The extension answered (or the host gave up with an error).
    Answer(std::result::Result<Option<Locations>, String>),
    /// No answer within the budget.
    TimedOut,
    /// The extension's queue is gone.
    Stopped,
}

/// What to do with the extension's answer.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Decision {
    /// Use these locations.
    Use(Locations),
    /// The extension has no definition here: use the symbol index, and remember that for this
    /// position and revision.
    Nothing,
    /// No usable answer this time (error, timeout, stopped): use the symbol index and ask again
    /// next time.
    Failed,
}

/// What to do with the extension's answer; everything but locations falls back to the symbol
/// index.
pub(crate) fn decide(waited: Waited) -> Decision {
    match waited {
        Waited::Answer(Ok(Some(answer))) if !answer.items.is_empty() => Decision::Use(answer),
        Waited::Answer(Ok(_)) => Decision::Nothing,
        Waited::Answer(Err(error)) => {
            tracing::debug!(%error, "language tool definition failed, using the symbol index");
            Decision::Failed
        }
        Waited::TimedOut | Waited::Stopped => Decision::Failed,
    }
}

/// `range` clamped to `text` and to character boundaries, so slicing and position
/// conversions cannot panic.
pub(crate) fn safe_range(text: &Rope, range: &Range<usize>) -> Range<usize> {
    let floor = |offset: usize| {
        let mut offset = offset.min(text.len());
        while offset > 0 && !text.is_char_boundary(offset) {
            offset -= 1;
        }
        offset
    };
    let start = floor(range.start);
    start..floor(range.end).max(start)
}

/// A cached answer.
#[derive(Clone)]
pub(crate) enum Cached {
    /// The extension had nothing: use the symbol index.
    Fallback,
    /// The extension's definitions.
    Links(Rc<Resolved>),
}

struct CacheEntry<T> {
    document: u64,
    revision: u64,
    offset: usize,
    origin: Range<usize>,
    value: T,
}

/// The last answers of one editor, per document handle, revision and position.
pub(crate) struct DefinitionCache<T> {
    entries: VecDeque<CacheEntry<T>>,
}

impl<T> Default for DefinitionCache<T> {
    fn default() -> Self {
        Self {
            entries: VecDeque::new(),
        }
    }
}

impl<T: Clone> DefinitionCache<T> {
    /// The answer for `offset` in `document` at `revision`: asked at that offset, or inside the
    /// symbol of an earlier answer.
    pub(crate) fn get(&self, document: u64, revision: u64, offset: usize) -> Option<T> {
        self.entries
            .iter()
            .find(|entry| {
                entry.document == document
                    && entry.revision == revision
                    && (entry.offset == offset || entry.origin.contains(&offset))
            })
            .map(|entry| entry.value.clone())
    }

    /// Remembers an answer; answers for older revisions of the document are dropped.
    pub(crate) fn put(
        &mut self,
        document: u64,
        revision: u64,
        offset: usize,
        origin: Range<usize>,
        value: T,
    ) {
        self.entries
            .retain(|entry| entry.document != document || entry.revision == revision);
        while self.entries.len() >= CACHE_SIZE {
            self.entries.pop_front();
        }
        self.entries.push_back(CacheEntry {
            document,
            revision,
            offset,
            origin,
            value,
        });
    }

    /// Number of answers kept.
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }
}

/// The shared cache of one editor's navigation provider.
pub(crate) type SharedCache = Rc<RefCell<DefinitionCache<Cached>>>;

/// One definition with its place in the file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Target {
    pub(crate) path: PathBuf,
    /// One-based line and column (characters); line 1 when the file could not be read.
    pub(crate) line: usize,
    pub(crate) column: usize,
    /// The line, trimmed, for the picker.
    pub(crate) line_text: String,
}

/// The place of `location` in its file.
pub(crate) fn target(location: &Location, file: &FileText) -> Target {
    let path = text::location_path(&location.path);
    let Some(content) = file.text() else {
        return Target {
            path,
            line: 1,
            column: 1,
            line_text: String::new(),
        };
    };
    let index = LineIndex::new(content);
    let place = text::place(content, &index, location.range.start);
    let line_text = content
        .get(place.line_range.clone())
        .unwrap_or_default()
        .trim()
        .chars()
        .take(200)
        .collect();
    Target {
        path,
        line: place.line + 1,
        column: place.column + 1,
        line_text,
    }
}

/// The definitions of one answer as the editor takes them.
pub(crate) struct Resolved {
    pub(crate) links: Vec<LocationLink>,
    /// Several targets: the symbol and the picker's entries.
    pick: Option<(String, Vec<DefinitionTarget>)>,
    /// The extension's name, shown in the picker.
    source: SharedString,
}

impl Resolved {
    /// Puts the picker's targets back for a link to the picker.
    fn restore_pick(&self, workspace: &WeakEntity<CresoWorkspace>, cx: &mut App) {
        let Some(pick) = self.pick.clone() else {
            return;
        };
        let source = self.source.clone();
        let _ = workspace.update(cx, |ws, _| {
            ws.symbols.pending_pick = Some(pick);
            ws.symbols.pending_pick_source = Some(source);
        });
    }
}

/// Picker entries for several targets.
pub(crate) fn picker_targets(
    symbol: &str,
    targets: &[Target],
    root: Option<&Path>,
) -> Vec<DefinitionTarget> {
    targets
        .iter()
        .map(|target| DefinitionTarget {
            path: target.path.clone(),
            relative_path: text::path_label(&target.path, root).0,
            line: target.line,
            column: target.column,
            name: symbol.to_owned(),
            signature: target.line_text.clone(),
            // Not shown: the picker shows the extension's name for these targets.
            kind: SymbolKind::Function,
            score: 0,
        })
        .collect()
}

/// Go to Definition through the language tool of `doc_id`, with `fallback` (the symbol index)
/// when the extension has nothing. `None` when no tool offers definitions here, or when the
/// cache already knows the extension has nothing: the caller asks the symbol index directly.
pub(crate) fn definitions<F>(
    workspace: &WeakEntity<CresoWorkspace>,
    doc_id: DocumentId,
    cache: &SharedCache,
    text: &Rope,
    offset: usize,
    fallback: F,
    cx: &mut App,
) -> Option<Task<Result<Vec<LocationLink>>>>
where
    F: FnOnce(&Rope, &mut App) -> Task<Result<Vec<LocationLink>>> + 'static,
{
    let (document, revision) = {
        let ws = workspace.upgrade()?;
        let ws = ws.read(cx);
        let tools = ws.editors.get(&doc_id)?.language.as_ref()?;
        if !tools.host.offers(tools.document, Navigation::Definition) {
            return None;
        }
        (tools.document, tools.diagnostics.revision())
    };
    let cached = cache.borrow().get(document, revision, offset);
    match cached {
        Some(Cached::Fallback) => return None,
        Some(Cached::Links(resolved)) => {
            resolved.restore_pick(workspace, cx);
            return Some(Task::ready(Ok(resolved.links.clone())));
        }
        None => {}
    }
    let workspace = workspace.clone();
    let cache = Rc::clone(cache);
    let original = text.clone();
    Some(cx.spawn(async move |cx| {
        cx.background_executor().timer(HOVER_DELAY).await;
        // The text may have changed during the delay: ask only about the text the editor
        // asked about. Unchanged revision, unchanged text.
        let sent = workspace
            .update(cx, |ws, cx| {
                if super::tool_revision(ws, doc_id) != Some((document, revision)) {
                    return Err(());
                }
                Ok(send_locate(ws, doc_id, Navigation::Definition, offset, cx))
            })
            .unwrap_or(Ok(None));
        let sent = match sent {
            Ok(Some(sent)) => sent,
            Ok(None) => return cx.update(|cx| fallback(&original, cx)).await,
            Err(()) => return Ok(Vec::new()),
        };
        let text = sent.text.clone();
        let extension = sent.extension.clone();
        let answer = decide(
            wait_for(
                sent.reply,
                cx.background_executor().timer(DEFINITION_BUDGET),
            )
            .await,
        );
        let word = text.word_range(offset).unwrap_or(offset..offset);
        let answer = match answer {
            Decision::Use(answer) => answer,
            Decision::Nothing => {
                cache
                    .borrow_mut()
                    .put(document, revision, offset, word, Cached::Fallback);
                return cx.update(|cx| fallback(&text, cx)).await;
            }
            Decision::Failed => return cx.update(|cx| fallback(&text, cx)).await,
        };
        let origin = safe_range(&text, &answer.origin.clone().unwrap_or(word));
        let resolved = resolve(&workspace, &text, origin.clone(), answer, extension, cx).await;
        let Some(resolved) = resolved else {
            return cx.update(|cx| fallback(&text, cx)).await;
        };
        let resolved = Rc::new(resolved);
        cache.borrow_mut().put(
            document,
            revision,
            offset,
            origin,
            Cached::Links(Rc::clone(&resolved)),
        );
        cx.update(|cx| resolved.restore_pick(&workspace, cx));
        Ok(resolved.links.clone())
    }))
}

/// Waits for the answer until `timer` fires. Dropping the reply on a timeout cancels the
/// request.
async fn wait_for(reply: LocateReply, timer: impl std::future::Future<Output = ()>) -> Waited {
    match select(pin!(reply.recv()), pin!(timer)).await {
        Either::Left((Ok(answer), _)) => Waited::Answer(answer),
        Either::Left((Err(_), _)) => Waited::Stopped,
        Either::Right(_) => Waited::TimedOut,
    }
}

#[expect(
    clippy::future_not_send,
    reason = "awaited on the foreground executor that owns the AsyncApp"
)]
/// Converts the extension's locations into links for the editor: one target jumps, several
/// open the picker. Files that are not open are read off the UI thread.
async fn resolve(
    workspace: &WeakEntity<CresoWorkspace>,
    text: &Rope,
    origin: Range<usize>,
    answer: Locations,
    extension: std::sync::Arc<str>,
    cx: &mut AsyncApp,
) -> Option<Resolved> {
    let items: Vec<Location> = answer.items.into_iter().take(MAX_TARGETS).collect();
    let (open, root) = workspace
        .update(cx, |ws, cx| {
            (
                super::open_texts(ws, items.iter().map(|item| item.path.as_str()), cx),
                super::project_root(ws),
            )
        })
        .ok()?;
    let targets = cx
        .background_executor()
        .spawn(async move { resolve_targets(&items, &open) })
        .await;
    let origin = safe_range(text, &origin);
    let origin_range = LspRange::new(
        text.offset_to_position(origin.start),
        text.offset_to_position(origin.end),
    );
    let link = |uri: Uri, position: Position| LocationLink {
        origin_selection_range: Some(origin_range),
        target_uri: uri,
        target_range: LspRange::new(position, position),
        target_selection_range: LspRange::new(position, position),
    };
    let source = SharedString::from(extension.to_string());
    if let [only] = targets.as_slice()
        && !creso_ssh::is_remote(&only.path)
        && let Some(uri) = crate::symbol_navigation::path_to_file_uri(&only.path)
    {
        let position = Position::new(
            u32::try_from(only.line.saturating_sub(1)).unwrap_or(0),
            u32::try_from(only.column.saturating_sub(1)).unwrap_or(0),
        );
        return Some(Resolved {
            links: vec![link(uri, position)],
            pick: None,
            source,
        });
    }
    // Several targets, or a remote one the file URI cannot carry: the picker opens them (one
    // target opens directly).
    let symbol = text.slice(origin).to_string();
    let pick = picker_targets(&symbol, &targets, root.as_deref());
    let uri = Uri::from_str(crate::symbol_navigation::AMBIGUOUS_PICKER_URI).ok()?;
    Some(Resolved {
        links: vec![link(uri, Position::new(0, 0))],
        pick: Some((symbol, pick)),
        source,
    })
}

/// Places of `items`, reading each file once: open documents from their text, others from
/// disk (bounded). Blocks.
fn resolve_targets(items: &[Location], open: &HashMap<String, Rope>) -> Vec<Target> {
    let mut files: HashMap<&str, FileText> = HashMap::new();
    items
        .iter()
        .map(|item| {
            let file = files.entry(item.path.as_str()).or_insert_with(|| {
                open.get(&item.path).map_or_else(
                    || text::read_file(Path::new(&item.path), text::MAX_READ_BYTES),
                    |rope| FileText::Text(rope.to_string()),
                )
            });
            target(item, file)
        })
        .collect()
}
