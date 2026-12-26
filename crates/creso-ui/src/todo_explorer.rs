//! TODO Explorer: `!` in Quick Open lists the `TODO`, `FIXME`, and `HACK` markers (or the
//! custom markers from Settings) of the active project and jumps to their lines.
//!
//! The project is scanned on demand: the first `!` query of a Quick Open session starts one
//! background scan whose results stream in and are reused while the query is refined. Closing
//! Quick Open drops the results and cancels a running scan, so nothing runs while it is unused.

mod results;
pub(crate) mod settings;
mod view;

pub(crate) use view::{marker_row, note_row};

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use creso_projects::{
    MarkerHit, MarkerQuery, MarkerSearchSummary, MarkerSet, relocate_marker, search_project_markers,
};
use gpui_kit::{Context, Task, Window};

use crate::modals::ActiveModal;
use crate::workspace::CresoWorkspace;
use results::{MAX_MARKERS, MarkerResults};

/// What a scan was started for; a different key needs a new scan.
#[derive(Debug, Clone, PartialEq, Eq)]
struct ScanKey {
    root: PathBuf,
    markers: Vec<String>,
    respect_gitignore: bool,
}

/// One running or finished scan. Dropping it cancels the background walk.
struct MarkerScan {
    id: u64,
    key: ScanKey,
    markers: MarkerSet,
    results: MarkerResults,
    cancel: Arc<AtomicBool>,
    _task: Task<()>,
}

impl Drop for MarkerScan {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

/// TODO Explorer state of a workspace: empty unless a `!` query is open in Quick Open.
#[derive(Default)]
pub(crate) struct TodoExplorerState {
    scan: Option<MarkerScan>,
    next_id: u64,
}

impl TodoExplorerState {
    /// Whether no scan is kept.
    #[cfg(test)]
    pub(crate) const fn is_idle(&self) -> bool {
        self.scan.is_none()
    }

    /// Drops the results and cancels a running scan.
    pub(crate) fn reset(&mut self) {
        self.scan = None;
    }

    fn current(&self, id: u64) -> Option<&MarkerScan> {
        self.scan.as_ref().filter(|scan| scan.id == id)
    }

    fn current_mut(&mut self, id: u64) -> Option<&mut MarkerScan> {
        self.scan.as_mut().filter(|scan| scan.id == id)
    }
}

enum ScanEvent {
    Batch(Vec<MarkerHit>),
    Done(MarkerSearchSummary),
}

/// Whether a Quick Open query is a TODO Explorer query (`!`, `!todo login`).
pub(crate) fn is_marker_query(query: &str) -> bool {
    query.trim_start().starts_with('!')
}

fn scan_key(ws: &CresoWorkspace) -> Option<ScanKey> {
    Some(ScanKey {
        root: ws.explorer.root_path()?.to_path_buf(),
        markers: ws.config.todo_markers.clone(),
        respect_gitignore: ws.config.explorer_respect_gitignore,
    })
}

/// Starts a scan of the active project unless one for the same project and settings is already
/// running or done. Cheap when nothing changed: called on every `!` keystroke.
pub(crate) fn ensure_scan(
    ws: &mut CresoWorkspace,
    window: &Window,
    cx: &Context<'_, CresoWorkspace>,
) {
    let Some(key) = scan_key(ws) else {
        ws.modal.todo_explorer.reset();
        return;
    };
    let state = &mut ws.modal.todo_explorer;
    if state.scan.as_ref().is_some_and(|scan| scan.key == key) {
        return;
    }
    let id = state.next_id;
    state.next_id = id.wrapping_add(1);
    let markers = MarkerSet::new(&key.markers);
    let cancel = Arc::new(AtomicBool::new(false));
    // Runs once this update returns. Replacing the old scan drops it, which cancels its walk.
    let task = spawn_marker_scan(
        id,
        key.clone(),
        markers.clone(),
        Arc::clone(&cancel),
        window,
        cx,
    );
    state.scan = Some(MarkerScan {
        id,
        key,
        markers,
        results: MarkerResults::default(),
        cancel,
        _task: task,
    });
}

/// The scan of the active project, if one was started for it.
fn active_scan(ws: &CresoWorkspace) -> Option<&MarkerScan> {
    let root = ws.explorer.root_path()?;
    ws.modal
        .todo_explorer
        .scan
        .as_ref()
        .filter(|scan| scan.key.root == root)
}

/// Quick Open rows for the text after `!`.
pub(crate) fn quick_open_hits(ws: &CresoWorkspace, raw: &str) -> Vec<MarkerHit> {
    let Some(scan) = active_scan(ws) else {
        return Vec::new();
    };
    let query = MarkerQuery::parse(raw, &scan.markers);
    scan.results
        .matches(&query)
        .shown
        .into_iter()
        .cloned()
        .collect()
}

/// The note under (or instead of) the marker list for the text after `!`.
pub(crate) fn list_note(ws: &CresoWorkspace, raw: &str, shown: usize) -> Option<String> {
    let Some(scan) = active_scan(ws) else {
        let note = if ws.explorer.root_path().is_some() {
            tr!("app.todo_explorer.type_to_search_this_project_for")
        } else {
            tr!("app.todo_explorer.open_a_project_to_find_its")
        };
        return (shown == 0).then(|| String::from(note));
    };
    if shown == 0 {
        return Some(scan.results.empty_note(&scan.markers));
    }
    let query = MarkerQuery::parse(raw, &scan.markers);
    let total = scan.results.matches(&query).total;
    scan.results.footer_note(shown, total)
}

/// Opens the file of `hit` at its marker. In an open tab whose text changed since the scan, the
/// marker is looked up again so the caret lands on it.
pub(crate) fn open_marker(
    ws: &mut CresoWorkspace,
    hit: MarkerHit,
    window: &Window,
    cx: &Context<'_, CresoWorkspace>,
) {
    // The editor holds the live text; the document may lag behind it until the next sync.
    let open_text = ws.tabs.document_id_for_path(&hit.full_path).and_then(|id| {
        ws.editors.get(&id).map_or_else(
            || ws.tabs.document(id).map(creso_core::Document::text),
            |slot| Some(slot.state.read(cx).text().to_string()),
        )
    });
    let (line, column) = open_text
        .and_then(|text| relocate_marker(&text, &hit))
        .unwrap_or((hit.line_number, hit.column));
    let select = u32::try_from(hit.marker.chars().count()).unwrap_or(0);
    ws.git.clear_active_diff();
    ws.open_file_at_location_selecting(hit.full_path, line, column, select, window, cx);
}

/// Takes in streamed markers. Drops the scan when Quick Open closed or the project changed in
/// the meantime. Returns whether the scan is still wanted.
fn take_events(ws: &mut CresoWorkspace, id: u64, events: Vec<ScanEvent>) -> bool {
    let quick_open = matches!(ws.modal.active, Some(ActiveModal::QuickOpen { .. }));
    let root = ws.explorer.root_path();
    let state = &mut ws.modal.todo_explorer;
    let still_wanted = state
        .current(id)
        .is_some_and(|scan| quick_open && root == Some(scan.key.root.as_path()));
    if !still_wanted {
        if state.current(id).is_some() {
            state.reset();
        }
        return false;
    }
    let Some(scan) = state.current_mut(id) else {
        return false;
    };
    for event in events {
        match event {
            ScanEvent::Batch(batch) => scan.results.append(batch),
            ScanEvent::Done(summary) => scan.results.finish(summary.truncated),
        }
    }
    true
}

fn spawn_marker_scan(
    id: u64,
    key: ScanKey,
    markers: MarkerSet,
    cancel: Arc<AtomicBool>,
    window: &Window,
    cx: &Context<'_, CresoWorkspace>,
) -> Task<()> {
    // Unbounded: a scan sends at most `MAX_MARKERS` markers, and a full channel must never block
    // the forwarding thread while the UI is busy.
    let (tx, rx) = async_channel::unbounded::<ScanEvent>();
    let worker_cancel = Arc::clone(&cancel);
    cx.spawn_in(window, async move |this, cx| {
        let worker = cx.background_executor().spawn(async move {
            let summary = forward_scan(&key, &markers, &worker_cancel, &tx);
            let _ = tx.send_blocking(ScanEvent::Done(summary));
        });
        while let Ok(first) = rx.recv().await {
            // Take everything that arrived meanwhile: one update and one render per wake-up.
            let mut events = vec![first];
            while let Ok(more) = rx.try_recv() {
                events.push(more);
            }
            let done = events
                .iter()
                .any(|event| matches!(event, ScanEvent::Done(_)));
            let wanted = this
                .update(cx, |ws, cx| {
                    let wanted = take_events(ws, id, events);
                    cx.notify();
                    wanted
                })
                .unwrap_or(false);
            if done || !wanted {
                break;
            }
        }
        cancel.store(true, Ordering::Relaxed);
        drop(rx);
        worker.await;
    })
}

/// Runs the parallel walk and forwards its batches to `tx` from this (background executor)
/// thread. The walk threads only feed a plain channel, so nothing wakes the UI from them.
fn forward_scan(
    key: &ScanKey,
    markers: &MarkerSet,
    cancel: &Arc<AtomicBool>,
    tx: &async_channel::Sender<ScanEvent>,
) -> MarkerSearchSummary {
    let (batch_tx, batch_rx) = std::sync::mpsc::channel::<Vec<MarkerHit>>();
    std::thread::scope(|scope| {
        let walk = scope.spawn(move || {
            search_project_markers(
                &key.root,
                markers,
                key.respect_gitignore,
                MAX_MARKERS,
                Arc::clone(cancel),
                move |batch| batch_tx.send(batch).is_ok(),
            )
        });
        // Ends when the walk is done and drops its sender.
        for batch in batch_rx {
            if tx.send_blocking(ScanEvent::Batch(batch)).is_err() {
                cancel.store(true, Ordering::Relaxed);
                break;
            }
        }
        walk.join().unwrap_or_default()
    })
}

#[cfg(test)]
mod tests {
    use super::is_marker_query;

    #[test]
    fn marker_queries_start_with_an_exclamation_mark() {
        assert!(is_marker_query("!"));
        assert!(is_marker_query("  !todo login"));
        assert!(!is_marker_query("main.rs"));
        assert!(!is_marker_query(">!"));
    }
}
