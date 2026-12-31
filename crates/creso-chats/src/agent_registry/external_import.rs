//! Chat-manager orchestration for discovering, scanning, importing, and undoing external chats.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use creso_agents::chat_files::{ChatFiles, KnownImportIds, UndoImportOutcome};
use creso_chats_client::protocol::{
    ExternalChatKey, ExternalChatScan, ExternalProject, ImportChatsReport, ImportedChatRecord,
    UndoImportChat, UndoImportReport,
};
use tracing::warn;

use super::{AgentRegistry, normalize_workspace_path};
use crate::context::Cx;
use crate::external_import::{self, ExternalLocations};
use crate::words::ChatError;

impl AgentRegistry {
    /// Discovers eligible local project folders in Claude Code, Codex, and Antigravity.
    pub(crate) fn discover_external_projects(
        cx: &mut Cx<'_>,
        done: impl FnOnce(Result<Vec<ExternalProject>, ChatError>, &mut Cx<'_>) + 'static,
    ) {
        let Some(reg) = cx.try_global::<Self>() else {
            done(Err(ChatError::RegistryUnavailable), cx);
            return;
        };
        let mut live_ids = HashSet::new();
        for runtime in reg.workspaces.values() {
            collect_live_session_ids(runtime, &mut live_ids);
        }
        let disk_rx = reg.persistence.with_files(cx, |files| {
            files.map_or_default(ChatFiles::all_creso_session_ids)
        });
        cx.spawn(async move |cx| {
            let mut creso_ids = disk_rx.recv().await.unwrap_or_default();
            creso_ids.extend(live_ids);
            let projects = cx
                .background_executor()
                .spawn(async move {
                    let locations = ExternalLocations::default_user();
                    external_import::discover_projects(&locations, &creso_ids)
                })
                .await;
            cx.update(|cx| done(Ok(projects), cx));
        })
        .detach();
    }

    /// Scans Claude Code, Codex, and Antigravity for unimported chats of local `project`.
    pub(crate) fn scan_external_chats(
        project: &Path,
        cx: &mut Cx<'_>,
        done: impl FnOnce(Result<ExternalChatScan, ChatError>, &mut Cx<'_>) + 'static,
    ) {
        if creso_ssh::is_remote(project) {
            done(Ok(ExternalChatScan::default()), cx);
            return;
        }
        let project = normalize_workspace_path(project);
        let Some(reg) = cx.try_global::<Self>() else {
            done(Err(ChatError::RegistryUnavailable), cx);
            return;
        };
        let live_known = live_known_import_ids(reg, &project);
        let proj_for_disk = project.clone();
        let disk_rx = reg.persistence.with_files(cx, move |files| {
            let files = files.map_err(ChatError::NotSaved)?;
            files
                .known_import_ids(&proj_for_disk)
                .map_err(|err| ChatError::ArchiveUnreadable(err.to_string()))
        });

        cx.spawn(async move |cx| {
            let mut known = match disk_rx.recv().await {
                Ok(Ok(known)) => known,
                Ok(Err(err)) => {
                    cx.update(|cx| done(Err(err), cx));
                    return;
                }
                Err(_) => {
                    cx.update(|cx| done(Err(ChatError::RegistryUnavailable), cx));
                    return;
                }
            };
            known.creso_session_ids.extend(live_known.creso_session_ids);
            known.imported.extend(live_known.imported);
            let scan = cx
                .background_executor()
                .spawn(async move {
                    let locations = ExternalLocations::default_user();
                    external_import::scan_project_chats(&locations, &project, &known)
                })
                .await;
            cx.update(|cx| done(Ok(scan), cx));
        })
        .detach();
    }

    /// Sequentially imports external chats into `project`'s archive through the chat manager.
    pub(crate) fn import_external_chats(
        project: &Path,
        selection: Option<Vec<ExternalChatKey>>,
        cx: &mut Cx<'_>,
        done: impl FnOnce(Result<ImportChatsReport, ChatError>, &mut Cx<'_>) + 'static,
    ) {
        if creso_ssh::is_remote(project) {
            done(
                Ok(ImportChatsReport {
                    project: project.to_path_buf(),
                    ..ImportChatsReport::default()
                }),
                cx,
            );
            return;
        }
        let project = normalize_workspace_path(project);
        let Some(reg) = cx.try_global::<Self>() else {
            done(Err(ChatError::RegistryUnavailable), cx);
            return;
        };
        let live_known = live_known_import_ids(reg, &project);
        let proj_for_disk = project.clone();
        let disk_rx = reg.persistence.with_files(cx, move |files| {
            let files = files.map_err(ChatError::NotSaved)?;
            files
                .known_import_ids(&proj_for_disk)
                .map_err(|err| ChatError::ArchiveUnreadable(err.to_string()))
        });

        cx.spawn(async move |cx| {
            let mut known = match disk_rx.recv().await {
                Ok(Ok(known)) => known,
                Ok(Err(err)) => {
                    cx.update(|cx| done(Err(err), cx));
                    return;
                }
                Err(_) => {
                    cx.update(|cx| done(Err(ChatError::RegistryUnavailable), cx));
                    return;
                }
            };
            known.creso_session_ids.extend(live_known.creso_session_ids);
            known.imported.extend(live_known.imported);

            let proj_for_scan = project.clone();
            let (selected_chats, unreadable) = cx
                .background_executor()
                .spawn(async move {
                    let locations = ExternalLocations::default_user();
                    let (scanned, unreadable) =
                        external_import::scan_project_raw(&locations, &proj_for_scan, &known);
                    let filtered = filter_selected_chats(scanned, selection);
                    (filtered, unreadable)
                })
                .await;

            let report =
                save_scanned_chats_sequentially(project, selected_chats, unreadable, cx).await;
            cx.update(|cx| done(Ok(report), cx));
        })
        .detach();
    }

    /// Removes chats from an earlier import unless the user has continued them since.
    pub(crate) fn undo_import_chats(
        project: &Path,
        chats: Vec<UndoImportChat>,
        cx: &mut Cx<'_>,
        done: impl FnOnce(Result<UndoImportReport, ChatError>, &mut Cx<'_>) + 'static,
    ) {
        if chats.is_empty() {
            done(Ok(UndoImportReport::default()), cx);
            return;
        }
        let project = normalize_workspace_path(project);
        if !cx.has_global::<Self>() {
            done(Err(ChatError::RegistryUnavailable), cx);
            return;
        }

        // Handle chats that are loaded in memory first; delegate unloaded/disk checks to ChatFiles.
        let mut removed = 0usize;
        let mut kept = 0usize;
        let mut disk_checks: Vec<UndoImportChat> = Vec::new();

        cx.update_global::<Self, _>(|reg, cx| {
            let Some(rt) = reg.workspaces.get_mut(&project) else {
                disk_checks = chats;
                return;
            };
            let mut close_local_ids = Vec::new();
            for item in chats {
                if rt.restoring_chats.contains(&item.chat_id) {
                    kept = kept.saturating_add(1);
                    continue;
                }
                if let Some(session) = rt.session_by_chat_id(&item.chat_id) {
                    let has_session = session
                        .remote_session_id
                        .as_deref()
                        .is_some_and(|id| !id.trim().is_empty())
                        || session
                            .previous_remote_session_id
                            .as_deref()
                            .is_some_and(|id| !id.trim().is_empty());
                    let continued = !session.needs_history_handoff
                        || has_session
                        || session.messages.len() > item.message_count
                        || session.run_state.is_busy()
                        || session.has_waiting_content();
                    if continued {
                        kept = kept.saturating_add(1);
                    } else {
                        close_local_ids.push((session.local_id, item.chat_id));
                    }
                    continue;
                }
                // Check archived chats via disk header so continued chats that were later
                // re-archived are never deleted.
                let grew_in_archive = rt
                    .saved
                    .archived_chats()
                    .iter()
                    .find(|chat| chat.id == item.chat_id)
                    .is_some_and(|chat| chat.message_count > item.message_count);
                if grew_in_archive {
                    kept = kept.saturating_add(1);
                } else {
                    disk_checks.push(item);
                }
            }
            for (local_id, chat_id) in close_local_ids {
                reg.close_hub_session(local_id);
                reg.session_index.remove(&local_id);
                if let Some(rt) = reg.workspaces.get_mut(&project) {
                    rt.sessions.retain(|s| s.local_id != local_id);
                }
                reg.persistence.delete(&project, &chat_id, cx);
                removed = removed.saturating_add(1);
            }
        });

        if disk_checks.is_empty() {
            done(Ok(UndoImportReport { removed, kept }), cx);
            return;
        }

        undo_import_chats_on_disk(project, disk_checks, removed, kept, cx, done);
    }
}

fn undo_import_chats_on_disk(
    project: PathBuf,
    disk_checks: Vec<UndoImportChat>,
    removed: usize,
    kept: usize,
    cx: &Cx<'_>,
    done: impl FnOnce(Result<UndoImportReport, ChatError>, &mut Cx<'_>) + 'static,
) {
    let proj_disk = project.clone();
    let disk_rx = cx
        .global::<AgentRegistry>()
        .persistence
        .with_files(cx, move |files| {
            let Ok(files) = files else {
                return (Vec::new(), 0usize);
            };
            let mut deleted_ids: Vec<String> = Vec::new();
            let mut disk_kept = 0usize;
            for item in disk_checks {
                match files.delete_imported_if_uncontinued(
                    &proj_disk,
                    &item.chat_id,
                    item.message_count,
                ) {
                    Ok(UndoImportOutcome::Deleted) => {
                        deleted_ids.push(item.chat_id);
                    }
                    Ok(UndoImportOutcome::KeptContinued) => {
                        disk_kept = disk_kept.saturating_add(1);
                    }
                    Ok(UndoImportOutcome::Missing) => {}
                    Err(err) => {
                        warn!(chat_id = %item.chat_id, %err, "Could not undo imported chat");
                    }
                }
            }
            (deleted_ids, disk_kept)
        });

    cx.spawn(async move |cx| {
        let (deleted_ids, disk_kept) = disk_rx.recv().await.unwrap_or_default();
        let disk_removed = deleted_ids.len();
        cx.update(|cx| {
            if !deleted_ids.is_empty() && cx.has_global::<AgentRegistry>() {
                cx.update_global::<AgentRegistry, _>(|reg, _| {
                    if let Some(rt) = reg.workspaces.get_mut(&project) {
                        for chat_id in &deleted_ids {
                            rt.saved.leave_archive(chat_id);
                        }
                    }
                });
            }
            let report = UndoImportReport {
                removed: removed.saturating_add(disk_removed),
                kept: kept.saturating_add(disk_kept),
            };
            done(Ok(report), cx);
        });
    })
    .detach();
}

fn filter_selected_chats(
    scanned: Vec<external_import::ScannedChat>,
    selection: Option<Vec<ExternalChatKey>>,
) -> Vec<external_import::ScannedChat> {
    match selection {
        Some(selected) => {
            let set: HashSet<(creso_agents::ExternalTool, String)> = selected
                .into_iter()
                .map(|k| (k.tool, k.external_id))
                .collect();
            scanned
                .into_iter()
                .filter(|c| set.contains(&(c.tool, c.external_id.clone())))
                .collect()
        }
        None => scanned,
    }
}

#[expect(
    clippy::future_not_send,
    reason = "runs on the chat manager's single-threaded foreground executor"
)]
async fn save_scanned_chats_sequentially(
    project: PathBuf,
    selected_chats: Vec<external_import::ScannedChat>,
    mut unreadable: usize,
    cx: &crate::context::AsyncCx,
) -> ImportChatsReport {
    let mut imported: Vec<ImportedChatRecord> = Vec::new();
    for item in selected_chats {
        let tool = item.tool;
        let external_id = item.external_id.clone();
        let proj_parse = project.clone();
        let parsed = cx
            .background_executor()
            .spawn(async move { external_import::read_scanned_chat(&proj_parse, item) })
            .await;

        let stored = match parsed {
            Ok(stored) => stored,
            Err(err) => {
                warn!(
                    tool = tool.display_name(),
                    %external_id,
                    %err,
                    "Skipping unreadable external chat during import"
                );
                unreadable = unreadable.saturating_add(1);
                continue;
            }
        };

        let chat_id = stored.id.clone();
        let message_count = stored.messages.len();
        let stored_for_disk = stored.clone();
        let proj_save = project.clone();
        let ext_id_check = external_id.clone();
        let save_rx = cx.update(|cx| {
            cx.try_global::<AgentRegistry>().map(|reg| {
                let dir = reg.persistence.dir().to_path_buf();
                reg.persistence.with_files(cx, move |files| {
                    let files = files.map_err(|e| e.to_string())?;
                    // Re-check inside the serialized persistence worker so concurrent imports for
                    // the same project can never write duplicate copies.
                    let latest = files
                        .known_import_ids(&proj_save)
                        .map_err(|e| e.to_string())?;
                    if latest.imported.contains(&(tool, ext_id_check.clone()))
                        || latest.creso_session_ids.contains(&ext_id_check)
                    {
                        return Ok::<Option<PathBuf>, String>(None);
                    }
                    files
                        .save(&proj_save, &stored_for_disk)
                        .map_err(|e| e.to_string())?;
                    Ok(Some(ChatFiles::file_of(
                        &dir,
                        &proj_save,
                        &stored_for_disk.id,
                    )))
                })
            })
        });
        let Some(save_rx) = save_rx else {
            break;
        };
        match save_rx.recv().await {
            Ok(Ok(Some(file))) => {
                let proj_note = project.clone();
                cx.update(|cx| {
                    if cx.has_global::<AgentRegistry>() {
                        cx.update_global::<AgentRegistry, _>(|reg, _| {
                            if let Some(rt) = reg.workspaces.get_mut(&proj_note) {
                                rt.saved.note_imported(&stored, file);
                            }
                        });
                    }
                });
                imported.push(ImportedChatRecord {
                    chat_id,
                    tool,
                    message_count,
                });
            }
            Ok(Ok(None)) => {}
            Ok(Err(err)) => {
                warn!(%chat_id, %err, "Failed saving imported chat");
                unreadable = unreadable.saturating_add(1);
            }
            Err(_) => break,
        }
    }

    ImportChatsReport {
        project,
        imported,
        unreadable,
    }
}

fn collect_live_session_ids(runtime: &super::WorkspaceAgentRuntime, out: &mut HashSet<String>) {
    for session in &runtime.sessions {
        if let Some(id) = session.remote_session_id.as_deref()
            && !id.is_empty()
        {
            out.insert(id.to_owned());
        }
        if let Some(id) = session.previous_remote_session_id.as_deref()
            && !id.is_empty()
        {
            out.insert(id.to_owned());
        }
    }
}

fn live_known_import_ids(reg: &AgentRegistry, project: &Path) -> KnownImportIds {
    let mut known = KnownImportIds::default();
    if let Some(runtime) = reg.workspaces.get(project) {
        collect_live_session_ids(runtime, &mut known.creso_session_ids);
        for session in &runtime.sessions {
            if let Some(origin) = &session.imported_from {
                known
                    .imported
                    .insert((origin.tool, origin.session_id.clone()));
            }
        }
    }
    known
}
