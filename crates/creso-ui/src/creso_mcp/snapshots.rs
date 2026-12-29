//! In-memory snapshot collection for CresoEdit's built-in read-only MCP server.
//!
//! Runs on the GPUI foreground executor only when an agent invokes a tool. Performs zero blocking
//! filesystem I/O and emits zero `cx.notify()` calls.

use std::path::Path;
use std::sync::Arc;

use creso_agents::creso_mcp::MAX_SELECTION_BYTES;
use creso_agents::creso_mcp::model::{
    AgentSnapshotEntry, CursorSnapshot, DiagnosticSeverity, DiagnosticSnapshot,
    DiagnosticsSnapshot, EditorSnapshot, OpenTabSnapshot, SelectionSnapshot,
};
use creso_extension_api::language::Severity;
use creso_kit::component::input::RopeExt as _;
use creso_kit::{App, BorrowAppContext as _};
use creso_ui_agents::agents_snapshot;

use super::CresoMcpService;
use crate::app_state::AppState;
use crate::workspace::CresoWorkspace;

/// Returns the revision-cached `Arc` snapshot of all workspace chats, rebuilding only on change.
pub(super) fn cached_agents_snapshot(cx: &mut App) -> Arc<[AgentSnapshotEntry]> {
    let Some(revision) = agents_snapshot::revision(cx) else {
        return Arc::from([]);
    };
    if let Some(cached) = cx
        .try_global::<CresoMcpService>()
        .and_then(|svc| svc.agents_cache.as_ref())
        .filter(|(rev, _)| *rev == revision)
        .map(|(_, entries)| Arc::clone(entries))
    {
        return cached;
    }

    let built = agents_snapshot::snapshot(cx);
    if cx.has_global::<CresoMcpService>() {
        cx.update_global::<CresoMcpService, _>(|svc, _| {
            svc.agents_cache = Some((revision, Arc::clone(&built)));
        });
    }
    built
}

/// Finds the open [`CresoWorkspace`] entity displaying `raw_cwd` or `canonical_cwd` without any
/// filesystem I/O on the UI thread.
fn find_workspace_for_cwd(
    raw_cwd: &Path,
    canonical_cwd: &Path,
    cx: &App,
) -> Option<creso_kit::Entity<CresoWorkspace>> {
    let app = cx.try_global::<AppState>()?;
    for tracked in &app.windows {
        let Some(entity) = tracked.workspace.upgrade() else {
            continue;
        };
        let Some(root) = entity.read(cx).explorer.root_path() else {
            continue;
        };
        if root == canonical_cwd || root == raw_cwd {
            return Some(entity);
        }
    }
    None
}

fn display_path(path: &Path, project_root: &Path) -> String {
    path.strip_prefix(project_root)
        .unwrap_or(path)
        .to_string_lossy()
        .into_owned()
}

/// Captures the active file, cursor, capped selection, and open tabs of the matching window.
pub(super) fn collect_editor_snapshot(
    raw_cwd: &Path,
    canonical_cwd: &Path,
    cx: &App,
) -> EditorSnapshot {
    let Some(entity) = find_workspace_for_cwd(raw_cwd, canonical_cwd, cx) else {
        return EditorSnapshot {
            project_root: canonical_cwd.to_path_buf(),
            window_open: false,
            active_file: None,
            cursor: None,
            selection: None,
            open_tabs: Vec::new(),
        };
    };
    let ws = entity.read(cx);
    let root = ws
        .explorer
        .root_path()
        .map_or_else(|| canonical_cwd.to_path_buf(), Path::to_path_buf);
    let active_doc = ws.active_focused_document();
    let active_id = active_doc.map(creso_core::Document::id);
    let active_file = active_doc.map(|doc| {
        doc.path()
            .map_or_else(|| doc.display_name(), |path| display_path(path, &root))
    });

    let (cursor, selection) =
        active_id
            .and_then(|id| ws.editors.get(&id))
            .map_or((None, None), |slot| {
                let editor = slot.state.read(cx);
                let pos = editor.cursor_position();
                let cursor = CursorSnapshot {
                    line: usize::try_from(pos.line).unwrap_or(0) + 1,
                    column: usize::try_from(pos.character).unwrap_or(0) + 1,
                };
                let range = editor.selected_range();
                let selection = if range.is_empty() {
                    None
                } else {
                    let text = editor.text();
                    let start_off = range.start.min(text.len());
                    let end_off = range.end.min(text.len()).max(start_off);
                    let start = text.offset_to_position(start_off);
                    let end = text.offset_to_position(end_off);
                    // Cap on the UI thread before allocating so selecting all in a large file never
                    // copies megabytes of text onto the UI thread.
                    let capped_end = end_off.min(start_off.saturating_add(MAX_SELECTION_BYTES));
                    let truncated = capped_end < end_off;
                    let safe_end = text.floor_char_boundary(capped_end).max(start_off);
                    let selected_text = text.slice(start_off..safe_end).to_string();
                    Some(SelectionSnapshot {
                        start: CursorSnapshot {
                            line: usize::try_from(start.line).unwrap_or(0) + 1,
                            column: usize::try_from(start.character).unwrap_or(0) + 1,
                        },
                        end: CursorSnapshot {
                            line: usize::try_from(end.line).unwrap_or(0) + 1,
                            column: usize::try_from(end.character).unwrap_or(0) + 1,
                        },
                        text: selected_text,
                        truncated,
                    })
                };
                (Some(cursor), selection)
            });

    let open_tabs = ws
        .tabs
        .documents()
        .iter()
        .map(|doc| OpenTabSnapshot {
            path: doc
                .path()
                .map_or_else(|| doc.display_name(), |path| display_path(path, &root)),
            unsaved: doc.is_dirty(),
            active: Some(doc.id()) == active_id,
        })
        .collect();

    EditorSnapshot {
        project_root: root,
        window_open: true,
        active_file,
        cursor,
        selection,
        open_tabs,
    }
}

/// Captures current diagnostics for open files in the matching project window.
pub(super) fn collect_diagnostics_snapshot(
    raw_cwd: &Path,
    canonical_cwd: &Path,
    cx: &App,
) -> DiagnosticsSnapshot {
    let Some(entity) = find_workspace_for_cwd(raw_cwd, canonical_cwd, cx) else {
        return DiagnosticsSnapshot {
            window_open: false,
            items: Vec::new(),
        };
    };
    let ws = entity.read(cx);
    let root = ws
        .explorer
        .root_path()
        .map_or_else(|| canonical_cwd.to_path_buf(), Path::to_path_buf);
    let rows = crate::language_tools::problems::collect(ws, cx);
    let items = rows
        .into_iter()
        .map(|row| DiagnosticSnapshot {
            display_path: display_path(&row.path, &root),
            absolute_path: row.path,
            line: row.line,
            column: row.column,
            severity: match row.severity {
                Severity::Error => DiagnosticSeverity::Error,
                Severity::Warning => DiagnosticSeverity::Warning,
                Severity::Info => DiagnosticSeverity::Information,
                Severity::Hint => DiagnosticSeverity::Hint,
            },
            message: row.message,
            code: row.code,
            source: row.source.to_string(),
        })
        .collect();
    DiagnosticsSnapshot {
        window_open: true,
        items,
    }
}
