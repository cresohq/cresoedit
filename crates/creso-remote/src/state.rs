//! Thread-safe bridge shared between CresoEdit's desktop `AppState` and the background HTTP/WS
//! remote companion server.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, RwLock};

use async_channel::{Receiver, Sender};
use tokio::sync::broadcast;

use crate::RemoteError;
use crate::auth::{ActivePairing, AuthManager, AuthenticatedDevice, PairFailure, PairedDeviceInfo};
use crate::protocol::{
    ArchivedChatSnapshot, ChatDetailDto, GitOverviewDto, RemoteCommand, RemoteServerStatus,
    ServerEvent, WorkspaceChatsResponse, WorkspaceOverviewDto, WorkspaceSnapshot,
};

/// Capacity of the WebSocket server-event broadcast channel.
const EVENT_BROADCAST_CAPACITY: usize = 256;

/// Shared snapshot & event hub connecting the desktop UI thread with the remote server thread.
#[derive(Debug, Clone)]
pub struct RemoteBridge {
    inner: Arc<RemoteBridgeInner>,
}

#[derive(Debug)]
struct RemoteBridgeInner {
    workspaces: RwLock<BTreeMap<String, WorkspaceSnapshot>>,
    auth: RwLock<AuthManager>,
    status: RwLock<RemoteServerStatus>,
    allow_approvals: AtomicBool,
    connected_clients: AtomicUsize,
    event_tx: broadcast::Sender<ServerEvent>,
    cmd_tx: Sender<RemoteCommand>,
    cmd_rx: Receiver<RemoteCommand>,
    host_name: String,
}

impl RemoteBridge {
    /// Creates a new bridge loading paired devices from `devices_store_path`.
    #[must_use]
    pub fn new(devices_store_path: PathBuf, allow_approvals: bool) -> Self {
        let (event_tx, _) = broadcast::channel(EVENT_BROADCAST_CAPACITY);
        let (cmd_tx, cmd_rx) = async_channel::unbounded();
        let host_name = resolve_host_name();

        Self {
            inner: Arc::new(RemoteBridgeInner {
                workspaces: RwLock::new(BTreeMap::new()),
                auth: RwLock::new(AuthManager::load_or_empty(devices_store_path)),
                status: RwLock::new(RemoteServerStatus::Stopped),
                allow_approvals: AtomicBool::new(allow_approvals),
                connected_clients: AtomicUsize::new(0),
                event_tx,
                cmd_tx,
                cmd_rx,
                host_name,
            }),
        }
    }

    /// Creates a new bridge backed by the default `remote-devices.json` location.
    #[must_use]
    pub fn with_default_store(allow_approvals: bool) -> Self {
        Self::new(AuthManager::default_store_path(), allow_approvals)
    }

    /// Returns the receiver used by the desktop UI to consume commands from remote clients.
    #[must_use]
    pub fn command_receiver(&self) -> Receiver<RemoteCommand> {
        self.inner.cmd_rx.clone()
    }

    /// Subscribes a WebSocket client to live [`ServerEvent`] broadcasts.
    #[must_use]
    pub fn subscribe_events(&self) -> broadcast::Receiver<ServerEvent> {
        self.inner.event_tx.subscribe()
    }

    /// Sends a command from a remote client to the desktop UI.
    ///
    /// # Errors
    ///
    /// Returns an error string if the desktop command receiver has been dropped.
    pub fn send_command(&self, cmd: RemoteCommand) -> Result<(), String> {
        self.inner
            .cmd_tx
            .try_send(cmd)
            .map_err(|err| format!("desktop command channel unavailable: {err}"))
    }

    /// Returns the host display name reported by `/api/v1/me`.
    #[must_use]
    pub fn host_name(&self) -> &str {
        &self.inner.host_name
    }

    /// Returns whether remote permission/plan approvals are currently enabled.
    #[must_use]
    pub fn allow_approvals(&self) -> bool {
        self.inner.allow_approvals.load(Ordering::Relaxed)
    }

    /// Updates whether remote permission/plan approvals are allowed and notifies clients.
    pub fn set_allow_approvals(&self, allow: bool) {
        let prev = self.inner.allow_approvals.swap(allow, Ordering::Relaxed);
        if prev != allow {
            self.broadcast(ServerEvent::HostSettingsUpdated {
                allow_approvals: allow,
            });
        }
    }

    /// Returns the current server runtime status.
    #[must_use]
    pub fn server_status(&self) -> RemoteServerStatus {
        let status = self
            .inner
            .status
            .read()
            .map_or_else(|_| RemoteServerStatus::Stopped, |guard| guard.clone());
        match status {
            RemoteServerStatus::Running {
                bound_addr,
                access_url,
                ..
            } => RemoteServerStatus::Running {
                bound_addr,
                access_url,
                connected_clients: self.connected_clients(),
            },
            other => other,
        }
    }

    /// Updates the current server runtime status.
    pub fn set_server_status(&self, status: RemoteServerStatus) {
        if let Ok(mut guard) = self.inner.status.write() {
            *guard = status;
        }
    }

    /// Number of currently connected WebSocket clients.
    #[must_use]
    pub fn connected_clients(&self) -> usize {
        self.inner.connected_clients.load(Ordering::Relaxed)
    }

    /// Increments the active WebSocket client counter.
    pub(crate) fn increment_clients(&self) {
        self.inner.connected_clients.fetch_add(1, Ordering::Relaxed);
    }

    /// Decrements the active WebSocket client counter.
    pub(crate) fn decrement_clients(&self) {
        self.inner.connected_clients.fetch_sub(1, Ordering::Relaxed);
    }

    /// Emits a [`ServerEvent`] to all currently connected WebSocket clients.
    pub fn broadcast(&self, event: ServerEvent) {
        let _ = self.inner.event_tx.send(event);
    }

    /// Replaces the complete map of open workspaces and emits delta events for connected clients.
    ///
    /// When no WebSocket clients are connected, snapshots are stored without computing overview
    /// diffs or delta events.
    pub fn sync_workspaces(&self, next: BTreeMap<String, WorkspaceSnapshot>) {
        if self.connected_clients() == 0 {
            if let Ok(mut guard) = self.inner.workspaces.write() {
                *guard = next;
            }
            return;
        }

        let (overviews_changed, overviews, events) = {
            let Ok(mut guard) = self.inner.workspaces.write() else {
                return;
            };
            let prev_overviews = sorted_overviews(&guard);
            let events = diff_workspace_snapshots(&guard, &next);
            *guard = next;
            let next_overviews = sorted_overviews(&guard);
            let overviews_changed = prev_overviews != next_overviews;
            (overviews_changed, next_overviews, events)
        };

        for event in events {
            self.broadcast(event);
        }
        if overviews_changed {
            self.broadcast(ServerEvent::WorkspacesUpdated {
                workspaces: overviews,
            });
        }
    }

    /// Drops all cached workspace snapshots from memory when no paired remote devices can access
    /// them.
    pub fn clear_workspaces(&self) {
        if let Ok(mut guard) = self.inner.workspaces.write()
            && !guard.is_empty()
        {
            guard.clear();
        }
    }

    /// Returns overviews for all currently open and pinned workspaces (open windows first).
    #[must_use]
    pub fn list_workspaces(&self) -> Vec<WorkspaceOverviewDto> {
        let Ok(guard) = self.inner.workspaces.read() else {
            return Vec::new();
        };
        sorted_overviews(&guard)
    }

    /// Returns overview, active/archived chat summaries, and provider options for one workspace.
    #[must_use]
    pub fn workspace_chats(&self, workspace_id: &str) -> Option<WorkspaceChatsResponse> {
        let guard = self.inner.workspaces.read().ok()?;
        let ws = guard.get(workspace_id)?;
        let workspace = ws.overview.clone()?;
        let active = ws.active_chats.iter().map(|c| c.summary.clone()).collect();
        let archived = ws
            .archived_chats
            .iter()
            .map(|c| c.summary.clone())
            .collect();
        Some(WorkspaceChatsResponse {
            workspace,
            active,
            archived,
            providers: ws.providers.clone(),
        })
    }

    /// Returns the full detail payload for an active chat.
    #[must_use]
    pub fn active_chat_detail(&self, workspace_id: &str, chat_id: &str) -> Option<ChatDetailDto> {
        let guard = self.inner.workspaces.read().ok()?;
        let ws = guard.get(workspace_id)?;
        ws.active_chats
            .iter()
            .find(|chat| chat.summary.chat_id == chat_id)
            .cloned()
    }

    pub(crate) fn archived_chat(
        &self,
        workspace_id: &str,
        chat_id: &str,
    ) -> Option<(PathBuf, ArchivedChatSnapshot)> {
        let guard = self.inner.workspaces.read().ok()?;
        let ws = guard.get(workspace_id)?;
        let chat = ws
            .archived_chats
            .iter()
            .find(|chat| chat.summary.chat_id == chat_id)?;
        Some((ws.root_path.clone(), chat.clone()))
    }

    /// Returns the lightweight Git overview for a workspace.
    #[must_use]
    pub fn workspace_git(&self, workspace_id: &str) -> Option<GitOverviewDto> {
        let guard = self.inner.workspaces.read().ok()?;
        let ws = guard.get(workspace_id)?;
        Some(ws.git.clone().unwrap_or_else(|| GitOverviewDto {
            is_repo: false,
            branch: String::new(),
            detached: false,
            upstream: None,
            ahead: 0,
            behind: 0,
            in_merge: false,
            in_rebase: false,
            staged: Vec::new(),
            unstaged: Vec::new(),
            untracked: Vec::new(),
            conflicted: Vec::new(),
        }))
    }

    /// Generates a new one-time pairing challenge.
    ///
    /// # Errors
    ///
    /// Returns [`RemoteError::Random`] if CSPRNG generation fails.
    pub fn start_pairing(&self) -> Result<ActivePairing, RemoteError> {
        let mut guard = self
            .inner
            .auth
            .write()
            .map_err(|_| RemoteError::Runtime(String::from("auth lock poisoned")))?;
        guard.start_pairing()
    }

    /// Cancels any active pairing challenge.
    pub fn cancel_pairing(&self) {
        if let Ok(mut guard) = self.inner.auth.write() {
            guard.cancel_pairing();
        }
    }

    /// Returns the currently active pairing challenge, if unexpired.
    #[must_use]
    pub fn active_pairing(&self) -> Option<ActivePairing> {
        self.inner
            .auth
            .read()
            .ok()
            .and_then(|guard| guard.active_pairing().cloned())
    }

    /// Lists all paired devices safe for UI display.
    #[must_use]
    pub fn list_devices(&self) -> Vec<PairedDeviceInfo> {
        self.inner
            .auth
            .read()
            .map_or_else(|_| Vec::new(), |guard| guard.list_devices())
    }

    /// Returns `true` when at least one mobile device is currently paired.
    #[must_use]
    pub fn has_paired_devices(&self) -> bool {
        self.inner
            .auth
            .read()
            .is_ok_and(|guard| !guard.list_devices().is_empty())
    }

    /// Revokes a single paired device by ID.
    pub fn revoke_device(&self, device_id: &str) -> bool {
        self.inner
            .auth
            .write()
            .is_ok_and(|mut guard| guard.revoke_device(device_id))
    }

    /// Revokes all paired devices.
    pub fn revoke_all_devices(&self) {
        if let Ok(mut guard) = self.inner.auth.write() {
            guard.revoke_all();
        }
    }

    pub(crate) fn redeem_pairing(
        &self,
        client_ip: std::net::IpAddr,
        code: &str,
        label: Option<&str>,
    ) -> Result<(PairedDeviceInfo, String), PairFailure> {
        let Ok(mut guard) = self.inner.auth.write() else {
            return Err(PairFailure::InvalidOrExpired);
        };
        guard.redeem_pairing(client_ip, code, label)
    }

    pub(crate) fn verify_token(&self, token: &str) -> Option<AuthenticatedDevice> {
        let mut guard = self.inner.auth.write().ok()?;
        guard.verify_token(token)
    }
}

fn sorted_overviews(workspaces: &BTreeMap<String, WorkspaceSnapshot>) -> Vec<WorkspaceOverviewDto> {
    let mut overviews: Vec<WorkspaceOverviewDto> = workspaces
        .values()
        .filter_map(|ws| ws.overview.clone())
        .collect();
    overviews.sort_by(|a, b| {
        (!a.window_open, a.name.to_ascii_lowercase(), &a.id).cmp(&(
            !b.window_open,
            b.name.to_ascii_lowercase(),
            &b.id,
        ))
    });
    overviews
}

fn diff_workspace_snapshots(
    prev: &BTreeMap<String, WorkspaceSnapshot>,
    next: &BTreeMap<String, WorkspaceSnapshot>,
) -> Vec<ServerEvent> {
    let mut events = Vec::new();
    for (ws_id, next_ws) in next {
        let prev_ws = prev.get(ws_id);
        let ws_name = next_ws
            .overview
            .as_ref()
            .map_or_else(|| ws_id.clone(), |o| o.name.clone());

        diff_workspace_chat_lists(ws_id, prev_ws, next_ws, &mut events);
        diff_workspace_active_chats(ws_id, &ws_name, prev_ws, next_ws, &mut events);

        if prev_ws.and_then(|ws| ws.git.as_ref()) != next_ws.git.as_ref()
            && let Some(git) = next_ws.git.clone()
        {
            events.push(ServerEvent::GitUpdated {
                workspace_id: ws_id.clone(),
                git,
            });
        }
    }
    events
}

fn diff_workspace_chat_lists(
    ws_id: &str,
    prev_ws: Option<&WorkspaceSnapshot>,
    next_ws: &WorkspaceSnapshot,
    events: &mut Vec<ServerEvent>,
) {
    let prev_active = prev_ws.map_or(&[][..], |ws| ws.active_chats.as_slice());
    let active_changed = prev_active.len() != next_ws.active_chats.len()
        || prev_active
            .iter()
            .zip(next_ws.active_chats.iter())
            .any(|(a, b)| a.summary != b.summary);

    let archived_changed = match prev_ws {
        Some(ws) if Arc::ptr_eq(&ws.archived_chats, &next_ws.archived_chats) => false,
        Some(ws) => {
            ws.archived_chats.len() != next_ws.archived_chats.len()
                || ws
                    .archived_chats
                    .iter()
                    .zip(next_ws.archived_chats.iter())
                    .any(|(a, b)| a.summary != b.summary)
        }
        None => !next_ws.archived_chats.is_empty(),
    };

    let prev_providers = prev_ws.map_or(&[][..], |ws| ws.providers.as_slice());
    let providers_changed = prev_providers != next_ws.providers.as_slice();

    if active_changed || archived_changed || providers_changed {
        let next_active = next_ws
            .active_chats
            .iter()
            .map(|c| c.summary.clone())
            .collect();
        let next_archived = next_ws
            .archived_chats
            .iter()
            .map(|c| c.summary.clone())
            .collect();
        events.push(ServerEvent::WorkspaceChatsChanged {
            workspace_id: ws_id.to_owned(),
            active: next_active,
            archived: next_archived,
            providers: next_ws.providers.clone(),
        });
    }
}

fn diff_workspace_active_chats(
    ws_id: &str,
    ws_name: &str,
    prev_ws: Option<&WorkspaceSnapshot>,
    next_ws: &WorkspaceSnapshot,
    events: &mut Vec<ServerEvent>,
) {
    for next_chat in &next_ws.active_chats {
        let prev_chat = prev_ws.and_then(|ws| {
            ws.active_chats
                .iter()
                .find(|c| c.summary.chat_id == next_chat.summary.chat_id)
        });

        if prev_chat.is_some_and(|prev| chat_details_equal(prev, next_chat)) {
            continue;
        }

        events.push(ServerEvent::ChatUpdated {
            workspace_id: ws_id.to_owned(),
            chat: Box::new(next_chat.clone()),
        });

        if let Some(hint) = build_notification_hint(ws_id, ws_name, prev_chat, next_chat) {
            events.push(hint);
        }
    }
}

fn chat_details_equal(left: &ChatDetailDto, right: &ChatDetailDto) -> bool {
    left.summary == right.summary
        && left.models == right.models
        && left.config_options == right.config_options
        && left.pending_permission == right.pending_permission
        && left.pending_plan == right.pending_plan
        && left.queued_prompts == right.queued_prompts
        && left.queue_items == right.queue_items
        && left.scheduled_items == right.scheduled_items
        && left.connecting_prompt_id == right.connecting_prompt_id
        && left.usage == right.usage
        && left.messages.len() == right.messages.len()
        && left
            .messages
            .iter()
            .zip(right.messages.iter())
            .all(|(a, b)| Arc::ptr_eq(a, b) || a == b)
}

fn build_notification_hint(
    ws_id: &str,
    ws_name: &str,
    prev_chat: Option<&ChatDetailDto>,
    next_chat: &ChatDetailDto,
) -> Option<ServerEvent> {
    use crate::protocol::RemoteRunState;

    let newly_waiting_permission = next_chat.pending_permission.is_some()
        && prev_chat.is_none_or(|p| p.pending_permission.is_none());
    let newly_waiting_plan =
        next_chat.pending_plan.is_some() && prev_chat.is_none_or(|p| p.pending_plan.is_none());
    if newly_waiting_permission || newly_waiting_plan {
        let message = next_chat
            .pending_permission
            .as_ref()
            .map(|p| p.title.clone())
            .or_else(|| next_chat.pending_plan.as_ref().and_then(|p| p.name.clone()))
            .unwrap_or_else(|| String::from("Approval required"));
        return Some(ServerEvent::NotificationHint {
            workspace_id: ws_id.to_owned(),
            workspace_name: ws_name.to_owned(),
            chat_id: next_chat.summary.chat_id.clone(),
            chat_title: next_chat.summary.title.clone(),
            kind: String::from("approval"),
            message,
        });
    }

    let prev = prev_chat?;
    if prev.summary.run_state == RemoteRunState::Working
        && next_chat.summary.run_state == RemoteRunState::Idle
    {
        return Some(ServerEvent::NotificationHint {
            workspace_id: ws_id.to_owned(),
            workspace_name: ws_name.to_owned(),
            chat_id: next_chat.summary.chat_id.clone(),
            chat_title: next_chat.summary.title.clone(),
            kind: String::from("turn_completed"),
            message: String::from("Agent finished turn"),
        });
    }
    if prev.summary.run_state != RemoteRunState::Error
        && next_chat.summary.run_state == RemoteRunState::Error
    {
        return Some(ServerEvent::NotificationHint {
            workspace_id: ws_id.to_owned(),
            workspace_name: ws_name.to_owned(),
            chat_id: next_chat.summary.chat_id.clone(),
            chat_title: next_chat.summary.title.clone(),
            kind: String::from("error"),
            message: next_chat
                .summary
                .last_error
                .clone()
                .unwrap_or_else(|| String::from("Agent error")),
        });
    }
    None
}

fn resolve_host_name() -> String {
    std::env::var("HOSTNAME")
        .or_else(|_| std::env::var("COMPUTERNAME"))
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| String::from("CresoEdit"))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::path::PathBuf;

    use crate::protocol::{WorkspaceOverviewDto, WorkspaceSnapshot};

    use super::RemoteBridge;

    #[test]
    fn identical_workspace_sync_emits_no_redundant_events() -> Result<(), Box<dyn std::error::Error>>
    {
        let dir = tempfile::tempdir()?;
        let bridge = RemoteBridge::new(dir.path().join("devices.json"), true);
        bridge.increment_clients();
        let mut rx = bridge.subscribe_events();

        let mut snap = BTreeMap::new();
        snap.insert(
            String::from("w-1"),
            WorkspaceSnapshot {
                overview: Some(WorkspaceOverviewDto {
                    id: String::from("w-1"),
                    name: String::from("cresoedit"),
                    path: String::from("/tmp/cresoedit"),
                    active_chat_count: 0,
                    archived_chat_count: 0,
                    working_count: 0,
                    approval_count: 0,
                    error_count: 0,
                    git_branch: Some(String::from("main")),
                    git_dirty_count: 0,
                    window_open: true,
                    pinned: false,
                }),
                root_path: PathBuf::from("/tmp/cresoedit"),
                active_chats: Vec::new(),
                archived_chats: std::sync::Arc::default(),
                git: None,
                providers: Vec::new(),
            },
        );

        // First sync emits WorkspacesUpdated.
        bridge.sync_workspaces(snap.clone());
        assert!(rx.try_recv().is_ok());

        // Second identical sync must emit nothing so clients don't lose scroll position.
        bridge.sync_workspaces(snap);
        assert!(rx.try_recv().is_err());

        bridge.clear_workspaces();
        assert_eq!(bridge.list_workspaces().len(), 0);
        assert!(!bridge.has_paired_devices());
        Ok(())
    }

    #[test]
    fn chat_details_equal_short_circuits_shared_arcs_and_detects_changes() {
        use std::sync::Arc;

        use creso_agents::{ChatMessage, ChatMessageRole, ProviderId, UsageSnapshot};

        use crate::protocol::{ChatDetailDto, ChatSummaryDto, RemoteRunState};

        let shared_msg = Arc::new(ChatMessage {
            id: 1,
            role: ChatMessageRole::Assistant,
            text: String::from("hello"),
            thinking: String::new(),
            tool_calls: Vec::new(),
            context_chips: Vec::new(),
            checkpoint: None,
            plan: None,
            is_streaming: false,
        });
        let base = ChatDetailDto {
            summary: ChatSummaryDto {
                chat_id: String::from("c-1"),
                workspace_id: String::from("w-1"),
                provider: ProviderId::Codex,
                provider_label: String::from("Codex"),
                profile_label: String::from("Default"),
                title: String::from("#1"),
                selected_model: None,
                run_state: RemoteRunState::Idle,
                has_pending_permission: false,
                has_pending_plan: false,
                archived: false,
                message_count: 1,
                updated_at_secs: 10,
                last_error: None,
            },
            messages: vec![Arc::clone(&shared_msg)],
            models: Vec::new(),
            config_options: Vec::new(),
            pending_permission: None,
            pending_plan: None,
            queued_prompts: Vec::new(),
            queue_items: Vec::new(),
            scheduled_items: Vec::new(),
            connecting_prompt_id: None,
            usage: UsageSnapshot::default(),
        };
        let identical = base.clone();
        assert!(super::chat_details_equal(&base, &identical));

        let mut modified = base.clone();
        modified.messages = vec![Arc::new(ChatMessage {
            text: String::from("hello world"),
            ..(*shared_msg).clone()
        })];
        assert!(!super::chat_details_equal(&base, &modified));

        let connecting = ChatDetailDto {
            connecting_prompt_id: Some(1),
            ..base.clone()
        };
        assert!(!super::chat_details_equal(&base, &connecting));
    }
}
