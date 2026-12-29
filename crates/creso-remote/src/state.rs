//! Thread-safe bridge shared between CresoEdit's desktop `AppState` and the background HTTP/WS
//! remote companion server.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, RwLock};

use async_channel::{Receiver, Sender};
use tokio::sync::{broadcast, watch};

use crate::RemoteError;
use crate::auth::{ActivePairing, AuthManager, AuthenticatedDevice, PairFailure, PairedDeviceInfo};
use crate::live_conversations::LiveConversations;
use crate::pilot::{PilotStatusDto, pilot_hints};
use crate::protocol::{
    ArchivedChatSnapshot, ChatDetailDto, GitOverviewDto, HostThemeDto, RemoteCommand,
    RemoteServerStatus, ServerEvent, WorkspaceChatsResponse, WorkspaceOverviewDto,
    WorkspaceSnapshot,
};
use crate::server::prompt_dedup::SentPrompts;

/// Capacity of the WebSocket server-event broadcast channel.
const EVENT_BROADCAST_CAPACITY: usize = 256;

/// Shared snapshot & event hub connecting the desktop UI thread with the remote server thread.
#[derive(Debug, Clone)]
pub struct RemoteBridge {
    inner: Arc<RemoteBridgeInner>,
}

/// Finds the picture of an icon by its path.
pub type IconLoader = fn(&str) -> Option<std::borrow::Cow<'static, [u8]>>;

#[derive(Debug)]
struct RemoteBridgeInner {
    host_icon: RwLock<Option<(String, IconLoader)>>,
    workspaces: RwLock<BTreeMap<String, WorkspaceSnapshot>>,
    /// Creso Pilot overviews by workspace ID (only workspaces whose Pilot was used).
    pilots: RwLock<BTreeMap<String, PilotStatusDto>>,
    /// Routines by workspace ID (only while Routines is on).
    routines: RwLock<BTreeMap<String, Vec<crate::routines::RoutineDto>>>,
    auth: RwLock<AuthManager>,
    status: RwLock<RemoteServerStatus>,
    allow_approvals: AtomicBool,
    /// Mirrors the host's Planned messages setting (Settings → Agents).
    planned_messages: AtomicBool,
    read_aloud: AtomicBool,
    /// Whether a CresoEdit is open that can do what the chats alone cannot (Live, Creso Pilot,
    /// routines, reading aloud).
    editor_open: AtomicBool,
    /// Colors of the desktop's active theme, once the desktop sent them.
    host_theme: RwLock<Option<HostThemeDto>>,
    /// Every theme installed in CresoEdit, for choosing one on the phone.
    themes: RwLock<Arc<Vec<HostThemeDto>>>,
    connected_clients: AtomicUsize,
    event_tx: broadcast::Sender<ServerEvent>,
    /// Bumped on every chat sync, so sessions update the chat their client has open.
    chat_changes: watch::Sender<u64>,
    live_bases: Mutex<live::LiveBases>,
    /// Bumped after devices were revoked, so open WebSocket sessions re-check their device.
    revocations: watch::Sender<u64>,
    /// Bumped when what the settings show changed: the server, clients, devices, or the pairing.
    news: watch::Sender<u64>,
    cmd_tx: Sender<RemoteCommand>,
    cmd_rx: Receiver<RemoteCommand>,
    host_name: String,
    /// Request IDs of recent prompts, so a retried prompt reaches the chat once.
    sent_prompts: SentPrompts,
    live_conversations: LiveConversations,
}

impl RemoteBridge {
    /// Creates a new bridge loading paired devices from `devices_store_path`.
    #[must_use]
    pub fn new(devices_store_path: PathBuf, allow_approvals: bool) -> Self {
        let (event_tx, _) = broadcast::channel(EVENT_BROADCAST_CAPACITY);
        let (cmd_tx, cmd_rx) = async_channel::unbounded();
        let host_name = crate::host_name::resolve_host_name();
        let live_conversations = LiveConversations::next_to(&devices_store_path);

        Self {
            inner: Arc::new(RemoteBridgeInner {
                workspaces: RwLock::new(BTreeMap::new()),
                pilots: RwLock::new(BTreeMap::new()),
                routines: RwLock::new(BTreeMap::new()),
                auth: RwLock::new(AuthManager::load_or_empty(devices_store_path)),
                status: RwLock::new(RemoteServerStatus::Stopped),
                allow_approvals: AtomicBool::new(allow_approvals),
                planned_messages: AtomicBool::new(true),
                read_aloud: AtomicBool::new(false),
                editor_open: AtomicBool::new(true),
                host_icon: RwLock::new(None),
                host_theme: RwLock::new(None),
                themes: RwLock::new(Arc::new(Vec::new())),
                connected_clients: AtomicUsize::new(0),
                event_tx,
                chat_changes: watch::Sender::new(0),
                live_bases: Mutex::default(),
                revocations: watch::Sender::new(0),
                news: watch::Sender::new(0),
                cmd_tx,
                cmd_rx,
                host_name,
                sent_prompts: SentPrompts::default(),
                live_conversations,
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

    pub(crate) fn prompts(&self) -> &SentPrompts {
        &self.inner.sent_prompts
    }

    /// The request IDs of recent prompts, for the program that serves the phones next.
    #[must_use]
    pub fn sent_prompts(&self) -> Vec<String> {
        self.inner.sent_prompts.all()
    }

    /// Takes over the request IDs of the program that served the phones before.
    pub fn remember_prompts(&self, prompts: Vec<String>) {
        let now = std::time::Instant::now();
        for prompt in prompts {
            self.inner.sent_prompts.first_time(&prompt, now);
        }
    }

    /// The saved conversations of Live.
    #[must_use]
    pub fn live_conversations(&self) -> &LiveConversations {
        &self.inner.live_conversations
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
            self.broadcast_host_settings();
        }
    }

    /// Returns whether the host allows planning prompts for later.
    #[must_use]
    pub fn planned_messages_enabled(&self) -> bool {
        self.inner.planned_messages.load(Ordering::Relaxed)
    }

    /// Mirrors the host's Planned messages setting and notifies clients when it changes.
    pub fn set_planned_messages_enabled(&self, enabled: bool) {
        let prev = self.inner.planned_messages.swap(enabled, Ordering::Relaxed);
        if prev != enabled {
            self.broadcast_host_settings();
        }
    }

    /// Returns whether phones can have chat replies read aloud. The editor speaks, so not without
    /// one.
    #[must_use]
    pub fn read_aloud_enabled(&self) -> bool {
        self.inner.read_aloud.load(Ordering::Relaxed) && self.is_editor_open()
    }

    /// Mirrors the host's Read replies aloud setting and notifies clients when it changes.
    pub fn set_read_aloud_enabled(&self, enabled: bool) {
        let prev = self.inner.read_aloud.swap(enabled, Ordering::Relaxed);
        if prev != enabled {
            self.broadcast_host_settings();
        }
    }

    fn broadcast_host_settings(&self) {
        self.broadcast(ServerEvent::HostSettingsUpdated {
            allow_approvals: self.allow_approvals(),
            planned_messages: self.planned_messages_enabled(),
            read_aloud: self.read_aloud_enabled(),
        });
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
        self.tell_news();
    }

    /// Number of currently connected WebSocket clients.
    #[must_use]
    pub fn connected_clients(&self) -> usize {
        self.inner.connected_clients.load(Ordering::Relaxed)
    }

    /// Increments the active WebSocket client counter.
    pub(crate) fn increment_clients(&self) {
        self.inner.connected_clients.fetch_add(1, Ordering::Relaxed);
        self.tell_news();
    }

    /// Decrements the active WebSocket client counter.
    pub(crate) fn decrement_clients(&self) {
        self.inner.connected_clients.fetch_sub(1, Ordering::Relaxed);
        self.tell_news();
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
            self.signal_chat_changes();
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

        self.signal_chat_changes();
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
        if let Ok(mut guard) = self.inner.pilots.write()
            && !guard.is_empty()
        {
            guard.clear();
        }
        self.clear_routines();
        self.clear_live_bases();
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
        let pilot = self.pilot_status(workspace_id);
        Some(WorkspaceChatsResponse {
            workspace,
            active,
            archived,
            providers: ws.providers.clone(),
            pilot,
        })
    }

    /// Last Creso Pilot overview of a workspace.
    #[must_use]
    pub fn pilot_status(&self, workspace_id: &str) -> Option<PilotStatusDto> {
        self.inner.pilots.read().ok()?.get(workspace_id).cloned()
    }

    /// Stores a workspace's Pilot overview. When it changed and clients are connected, sends
    /// [`ServerEvent::PilotUpdated`] and notification hints for finished issues and for waiting
    /// on a provider.
    pub fn sync_pilot(&self, workspace_id: &str, workspace_name: &str, next: PilotStatusDto) {
        let previous = {
            let Ok(mut guard) = self.inner.pilots.write() else {
                return;
            };
            if guard.get(workspace_id) == Some(&next) {
                return;
            }
            guard.insert(workspace_id.to_owned(), next.clone())
        };
        if self.connected_clients() == 0 {
            return;
        }
        for (kind, message) in pilot_hints(previous.as_ref(), &next) {
            self.broadcast(ServerEvent::NotificationHint {
                workspace_id: workspace_id.to_owned(),
                workspace_name: workspace_name.to_owned(),
                chat_id: next
                    .current
                    .as_ref()
                    .and_then(|c| c.chat_id.clone())
                    .unwrap_or_default(),
                chat_title: String::from("Creso Pilot"),
                kind: kind.to_owned(),
                message,
            });
        }
        self.broadcast(ServerEvent::PilotUpdated {
            workspace_id: workspace_id.to_owned(),
            pilot: Box::new(next),
        });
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
        let pairing = guard.start_pairing();
        drop(guard);
        self.tell_news();
        pairing
    }

    /// Cancels any active pairing challenge.
    pub fn cancel_pairing(&self) {
        if let Ok(mut guard) = self.inner.auth.write() {
            guard.cancel_pairing();
        }
        self.tell_news();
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

    /// Subscribes a WebSocket session to revoke notifications (see [`Self::is_device_paired`]).
    pub(crate) fn subscribe_revocations(&self) -> watch::Receiver<u64> {
        self.inner.revocations.subscribe()
    }

    /// Returns `true` while the device with this ID is still paired.
    pub(crate) fn is_device_paired(&self, device_id: &str) -> bool {
        self.inner
            .auth
            .read()
            .is_ok_and(|guard| guard.has_device(device_id))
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
        let paired = guard.redeem_pairing(client_ip, code, label);
        drop(guard);
        if paired.is_ok() {
            self.tell_news();
        }
        paired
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
            archived: Some(next_archived),
            providers: Some(next_ws.providers.clone()),
            only_active_changed: !archived_changed && !providers_changed,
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
        && left.offers_steering == right.offers_steering
        && left.can_steer == right.can_steer
        && left.background_tasks == right.background_tasks
        && left.usage == right.usage
        && left.switch == right.switch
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
    // A chat with background tasks or a pending wake-up is `Idle` but not finished.
    let has_background_work = next_chat.summary.background_task_count > 0
        || next_chat.summary.background_wakeup.is_some();
    if prev.summary.run_state == RemoteRunState::Working
        && next_chat.summary.run_state == RemoteRunState::Idle
        && !has_background_work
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
        && next_chat.summary.usage_limit_continue_at_secs.is_none()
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

mod devices;
mod editor;
mod host_theme;
mod live;
mod routines;
#[cfg(test)]
mod tests;
