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
        cx: &Cx<'_>,
        done: impl FnOnce(Result<Vec<ExternalProject>, ChatError>, &mut Cx<'_>) + 'static,
    ) {
        cx.spawn(async move |cx| {
            let (locations, candidates) = read_candidates(None, cx).await;
            let known = match known_sessions(None, cx).await {
                Ok(known) => known,
                Err(err) => return cx.update(|cx| done(Err(err), cx)),
            };
            let projects = cx
                .background_executor()
                .spawn(async move {
                    external_import::discover_projects(
                        &locations,
                        candidates,
                        &known.creso_session_ids,
                    )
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
        cx.spawn(async move |cx| {
            let target = project.clone();
            let (_, candidates) = read_candidates(Some(target), cx).await;
            let known = match known_sessions(Some(&project), cx).await {
                Ok(known) => known,
                Err(err) => return cx.update(|cx| done(Err(err), cx)),
            };
            let scan = cx
                .background_executor()
                .spawn(async move { external_import::scan_project_chats(candidates, &known) })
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
        if !cx.has_global::<Self>() {
            return done(Err(ChatError::RegistryUnavailable), cx);
        }
        let gate = cx.update_global::<Self, _>(|reg, _| {
            reg.imports.entry(project.clone()).or_default().clone()
        });
        cx.spawn(async move |cx| {
            let guard = gate.lock_owned().await;
            cx.update(|cx| {
                let key = project.clone();
                Self::import_locked(project, selection, cx, move |result, cx| {
                    drop(guard);
                    if cx.has_global::<Self>() {
                        cx.update_global::<Self, _>(|reg, _| {
                            if reg
                                .imports
                                .get(&key)
                                .is_some_and(|gate| std::sync::Arc::strong_count(gate) == 1)
                            {
                                reg.imports.remove(&key);
                            }
                        });
                    }
                    done(result, cx);
                });
            });
        })
        .detach();
    }

    fn import_locked(
        project: PathBuf,
        selection: Option<Vec<ExternalChatKey>>,
        cx: &Cx<'_>,
        done: impl FnOnce(Result<ImportChatsReport, ChatError>, &mut Cx<'_>) + 'static,
    ) {
        cx.spawn(async move |cx| {
            let target = project.clone();
            let (_, candidates) = read_candidates(Some(target), cx).await;
            let known = match known_sessions(Some(&project), cx).await {
                Ok(known) => known,
                Err(err) => return cx.update(|cx| done(Err(err), cx)),
            };
            let (selected_chats, unreadable) = cx
                .background_executor()
                .spawn(async move {
                    let (scanned, unreadable) =
                        external_import::scan_project_raw(candidates, &known);
                    (filter_selected_chats(scanned, selection), unreadable)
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
        // Hold uncontinued open chats out of the command path while deletion is pending.
        let mut pending = Vec::new();
        let mut kept = 0usize;
        let mut disk_checks: Vec<UndoImportChat> = Vec::new();

        cx.update_global::<Self, _>(|reg, _| {
            let Some(rt) = reg.workspaces.get_mut(&project) else {
                disk_checks = chats;
                return;
            };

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
                        let local_id = session.local_id;
                        if let Some(index) = rt.sessions.iter().position(|s| s.local_id == local_id)
                        {
                            pending.push(rt.sessions.remove(index));
                        }
                        disk_checks.push(item);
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
        });

        if disk_checks.is_empty() {
            done(
                Ok(UndoImportReport {
                    kept,
                    ..UndoImportReport::default()
                }),
                cx,
            );
            return;
        }

        undo_import_chats_on_disk(project, disk_checks, pending, kept, cx, done);
    }
}

#[expect(clippy::future_not_send, reason = "manager foreground executor")]
async fn read_candidates(
    project: Option<PathBuf>,
    cx: &crate::context::AsyncCx,
) -> (ExternalLocations, external_import::ReaderScan) {
    #[cfg(test)]
    let locations = cx.update(|cx| {
        cx.try_global::<AgentRegistry>()
            .and_then(|reg| reg.import_locations.clone())
    });
    cx.background_executor()
        .spawn(async move {
            #[cfg(not(test))]
            let locations = ExternalLocations::default_user();
            #[cfg(test)]
            let locations = locations.unwrap_or_else(ExternalLocations::default_user);
            let candidates = external_import::candidates(&locations, project.as_deref());
            (locations, candidates)
        })
        .await
}

#[expect(clippy::future_not_send, reason = "manager foreground executor")]
async fn known_sessions(
    project: Option<&Path>,
    cx: &crate::context::AsyncCx,
) -> Result<KnownImportIds, ChatError> {
    let rx = cx
        .update(|cx| {
            let reg = cx.try_global::<AgentRegistry>()?;
            let earlier = reg.persistence.earlier();
            let mut known = live_known_import_ids(reg, project);
            let project = project.map(Path::to_owned);
            Some(reg.persistence.with_files(cx, move |files| {
                let files = files.map_err(ChatError::NotSaved)?;
                let unreadable = |err: creso_agents::chat_files::ChatFilesError| {
                    ChatError::ArchiveUnreadable(err.to_string())
                };
                known
                    .creso_session_ids
                    .extend(files.import_exclusions(&earlier).map_err(unreadable)?);
                if let Some(project) = project {
                    known.imported.extend(
                        files
                            .known_import_ids(&project)
                            .map_err(unreadable)?
                            .imported,
                    );
                }
                Ok(known)
            }))
        })
        .ok_or(ChatError::RegistryUnavailable)?;
    rx.recv()
        .await
        .unwrap_or(Err(ChatError::RegistryUnavailable))
}

fn undo_import_chats_on_disk(
    project: PathBuf,
    disk_checks: Vec<UndoImportChat>,
    pending: Vec<crate::agent_panel::state::AgentSessionState>,
    kept: usize,
    cx: &Cx<'_>,
    done: impl FnOnce(Result<UndoImportReport, ChatError>, &mut Cx<'_>) + 'static,
) {
    let proj_disk = project.clone();
    let disk_rx = cx
        .global::<AgentRegistry>()
        .persistence
        .with_files(cx, move |files| {
            let files = files.map_err(ChatError::NotSaved)?;
            let mut failed = Vec::new();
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
                        failed.push(item.chat_id.clone());
                        warn!(chat_id = %item.chat_id, %err, "Could not undo imported chat");
                    }
                }
            }
            Ok((deleted_ids, disk_kept, failed))
        });

    cx.spawn(async move |cx| {
        let (deleted_ids, disk_kept, failed) = match disk_rx
            .recv()
            .await
            .unwrap_or(Err(ChatError::RegistryUnavailable))
        {
            Ok(result) => result,
            Err(error) => {
                return cx.update(|cx| {
                    finish_pending(cx, &project, pending, &[]);
                    done(Err(error), cx);
                });
            }
        };
        let disk_removed = deleted_ids.len();
        cx.update(|cx| {
            finish_pending(cx, &project, pending, &deleted_ids);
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
                failed: failed.len(),
                failed_chat_ids: failed,
                removed: disk_removed,
                kept: kept.saturating_add(disk_kept),
            };
            done(Ok(report), cx);
        });
    })
    .detach();
}

fn finish_pending(
    cx: &mut Cx<'_>,
    project: &Path,
    pending: Vec<crate::agent_panel::state::AgentSessionState>,
    deleted: &[String],
) {
    if pending.is_empty() || !cx.has_global::<AgentRegistry>() {
        return;
    }
    cx.update_global::<AgentRegistry, _>(|reg, _| {
        for session in pending {
            if !deleted.contains(&session.chat_id)
                && let Some(rt) = reg.workspaces.get_mut(project)
            {
                rt.sessions.push(session);
            } else {
                reg.close_hub_session(session.local_id);
                reg.session_index.remove(&session.local_id);
            }
        }
    });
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
    let mut archive = Vec::new();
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
        let stored_for_disk = stored;
        let proj_save = project.clone();

        let save_rx = cx.update(|cx| {
            cx.try_global::<AgentRegistry>().map(|reg| {
                let dir = reg.persistence.dir().to_path_buf();
                reg.persistence.with_files(cx, move |files| {
                    let files = files.map_err(|e| e.to_string())?;
                    files
                        .save(&proj_save, &stored_for_disk)
                        .map_err(|e| e.to_string())?;
                    Ok::<_, String>(creso_agents::ArchivedChat::new(
                        &stored_for_disk,
                        None,
                        ChatFiles::file_of(&dir, &proj_save, &stored_for_disk.id),
                    ))
                })
            })
        });
        let Some(save_rx) = save_rx else {
            break;
        };
        match save_rx.recv().await {
            Ok(Ok(entry)) => {
                archive.push(entry);
                imported.push(ImportedChatRecord {
                    chat_id,
                    tool,
                    message_count,
                });
            }

            Ok(Err(err)) => {
                warn!(%chat_id, %err, "Failed saving imported chat");
                unreadable = unreadable.saturating_add(1);
            }
            Err(_) => break,
        }
    }

    if !archive.is_empty() {
        cx.update(|cx| {
            if cx.has_global::<AgentRegistry>() {
                cx.update_global::<AgentRegistry, _>(|reg, _| {
                    if let Some(rt) = reg.workspaces.get_mut(&project) {
                        rt.saved.note_imported(archive);
                    }
                });
            }
        });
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

fn live_known_import_ids(reg: &AgentRegistry, project: Option<&Path>) -> KnownImportIds {
    let mut known = KnownImportIds::default();
    for runtime in reg.workspaces.values() {
        collect_live_session_ids(runtime, &mut known.creso_session_ids);
    }
    if let Some(runtime) = project.and_then(|path| reg.workspaces.get(path)) {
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
