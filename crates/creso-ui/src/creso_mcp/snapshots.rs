//! In-memory snapshot collection for CresoEdit's built-in read-only MCP server.
//!
//! Runs on the GPUI foreground executor only when an agent invokes a tool. Performs zero blocking
//! filesystem I/O and emits zero `cx.notify()` calls.

use std::collections::HashSet;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash as _, Hasher as _};
use std::path::Path;
use std::sync::Arc;
use std::time::SystemTime;

use creso_agents::creso_mcp::MAX_SELECTION_BYTES;
use creso_agents::creso_mcp::model::{
    AgentSnapshotEntry, AgentStatus, CursorSnapshot, DiagnosticSeverity, DiagnosticSnapshot,
    DiagnosticsSnapshot, EditorSnapshot, OpenTabSnapshot, SelectionSnapshot,
};
use creso_agents::{AgentRunState, collect_chat_edited_files};
use creso_extension_api::language::Severity;
use creso_kit::component::input::RopeExt as _;
use creso_kit::{App, BorrowAppContext as _};
use creso_ui_agents::editor::AppChats as _;

use super::CresoMcpService;
use crate::agent_registry::AgentRegistry;
use crate::app_state::AppState;
use crate::workspace::CresoWorkspace;

/// Computes a cheap zero-allocation fingerprint of the hub's live chats so
/// [`cached_agents_snapshot`] only rebuilds the `Arc<[AgentSnapshotEntry]>` when chat state
/// actually changed.
fn agent_registry_revision(reg: &AgentRegistry) -> u64 {
    let mut hasher = DefaultHasher::new();
    reg.workspaces.len().hash(&mut hasher);
    for (root, rt) in &reg.workspaces {
        root.hash(&mut hasher);
        rt.sessions.len().hash(&mut hasher);
        for session in &rt.sessions {
            session.chat_id.hash(&mut hasher);
            session.title.hash(&mut hasher);
            session.provider.hash(&mut hasher);
            session.selected_model.hash(&mut hasher);
            std::mem::discriminant(&session.run_state).hash(&mut hasher);
            session
                .has_background_work(SystemTime::now())
                .hash(&mut hasher);
            session.cwd.hash(&mut hasher);
            session.ephemeral.hash(&mut hasher);
            session.opened_at_ms.hash(&mut hasher);
            session.messages.len().hash(&mut hasher);
            for msg in &session.messages {
                msg.tool_calls.len().hash(&mut hasher);
                for call in &msg.tool_calls {
                    call.name.hash(&mut hasher);
                    call.summary.hash(&mut hasher);
                    std::mem::discriminant(&call.status).hash(&mut hasher);
                    call.touched_files.hash(&mut hasher);
                }
                if let Some(cp) = &msg.checkpoint {
                    for path in cp.changed_paths() {
                        path.hash(&mut hasher);
                    }
                }
            }
            if let Some(stored) = rt.chat_store.chats.iter().find(|c| c.id == session.chat_id) {
                stored.updated_at_secs.hash(&mut hasher);
            }
        }
        rt.chat_store.chats.len().hash(&mut hasher);
        for stored in &rt.chat_store.chats {
            stored.id.hash(&mut hasher);
            stored.title.hash(&mut hasher);
            stored.provider.hash(&mut hasher);
            stored.model_id.hash(&mut hasher);
            stored.cwd.hash(&mut hasher);
            stored.archived.hash(&mut hasher);
            stored.updated_at_secs.hash(&mut hasher);
            stored.messages.len().hash(&mut hasher);
        }
    }
    hasher.finish()
}

/// Returns the revision-cached `Arc` snapshot of all workspace chats, rebuilding only on change.
pub(super) fn cached_agents_snapshot(cx: &mut App) -> Arc<[AgentSnapshotEntry]> {
    let Some(reg) = cx.chat_state::<AgentRegistry>() else {
        return Arc::from([]);
    };
    let revision = agent_registry_revision(reg);
    if let Some(cached) = cx
        .try_global::<CresoMcpService>()
        .and_then(|svc| svc.agents_cache.as_ref())
        .filter(|(rev, _)| *rev == revision)
        .map(|(_, entries)| Arc::clone(entries))
    {
        return cached;
    }

    let built = build_agents_snapshot(reg);
    if cx.has_global::<CresoMcpService>() {
        cx.update_global::<CresoMcpService, _>(|svc, _| {
            svc.agents_cache = Some((revision, Arc::clone(&built)));
        });
    }
    built
}

fn build_agents_snapshot(reg: &AgentRegistry) -> Arc<[AgentSnapshotEntry]> {
    let mut entries = Vec::new();
    for (root, rt) in &reg.workspaces {
        let mut seen = HashSet::new();
        for session in &rt.sessions {
            seen.insert(session.chat_id.as_str());
            let stored = rt.chat_store.chats.iter().find(|c| c.id == session.chat_id);
            let status = map_run_state(
                session.run_state,
                session.has_background_work(SystemTime::now()),
            );
            let stored_updated = stored.map_or(0, |chat| chat.updated_at_secs);
            let opened_secs = session.opened_at_ms / 1000;
            // Do not bake `now_secs` into the cached snapshot; `filter_and_format_agents` applies
            // live timestamps for active sessions on each call.
            let updated_at_secs = stored_updated.max(opened_secs);
            let edited_files = session
                .edited_files()
                .into_iter()
                .map(|p| p.to_string_lossy().into_owned())
                .collect();
            entries.push(AgentSnapshotEntry {
                chat_id: session.chat_id.clone(),
                title: session.title.clone(),
                provider: session.provider.display_name().to_owned(),
                model: session.selected_model.clone(),
                status,
                project_root: root.clone(),
                cwd: session.cwd.clone(),
                // Branch is resolved fresh from `.git/HEAD` on the background worker thread.
                branch: None,
                edited_files,
                updated_at_secs,
                archived: false,
                ephemeral: session.ephemeral,
            });
        }

        for stored in &rt.chat_store.chats {
            if seen.contains(stored.id.as_str()) {
                continue;
            }
            let edited_files =
                collect_chat_edited_files(stored.messages.iter().map(Arc::as_ref), &stored.cwd)
                    .into_iter()
                    .map(|p| p.to_string_lossy().into_owned())
                    .collect();
            entries.push(AgentSnapshotEntry {
                chat_id: stored.id.clone(),
                title: stored.title.clone(),
                provider: stored.provider.display_name().to_owned(),
                model: stored.model_id.clone(),
                status: AgentStatus::Idle,
                project_root: root.clone(),
                cwd: stored.cwd.clone(),
                branch: None,
                edited_files,
                updated_at_secs: stored.updated_at_secs,
                archived: stored.archived,
                ephemeral: false,
            });
        }
    }
    Arc::from(entries)
}

const fn map_run_state(state: AgentRunState, background: bool) -> AgentStatus {
    match state {
        AgentRunState::Connecting | AgentRunState::Working => AgentStatus::Working,
        AgentRunState::WaitingForApproval => AgentStatus::WaitingForApproval,
        AgentRunState::Idle if background => AgentStatus::Background,
        AgentRunState::Idle => AgentStatus::Idle,
        AgentRunState::Error => AgentStatus::Failed,
    }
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
