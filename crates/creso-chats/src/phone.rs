//! The Remote Companion: serves the paired phones as long as the chat manager runs, with or
//! without an editor.
//!
//! What the phones show follows the chats: a change wakes `follow`, which looks at most a few
//! times a second and does nothing while no phone is connected or paired. What only an editor can
//! do goes there (`calls.rs`).

mod calls;
mod connect;
mod server;
mod spoken;
#[cfg(test)]
mod tests;

use std::any::TypeId;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use async_channel::Receiver;
use creso_chats_client::computers::{ComputerStore, EndedBy};
use creso_chats_client::project::display_name;
use creso_chats_client::protocol::{Answer, EditorAnswer, PhoneCommand, PhonePairing, PhoneStatus};
use creso_core::clock::unix_secs;
use creso_remote::{
    DeviceKind, RemoteBridge, RemoteCommand, RemoteServerConfig, RemoteServerStatus,
    WorkspaceSnapshot, workspace_id_for_path,
};
use futures_util::StreamExt as _;
use futures_util::stream::FuturesUnordered;
use tokio::sync::Notify;
use tracing::warn;

use crate::agent_registry::{AgentRegistry, SharedCliState};
use crate::clients::ClientId;
use crate::context::{AsyncCx, Cx, Reads, Task};
use crate::editors::{Editors, PhoneViews as _};
use crate::words::ChatError;
use calls::Call;
use server::{Serving, serve, server_config};

/// Between two looks at the chats while a phone is connected.
const PAUSE: Duration = Duration::from_millis(200);
/// Between two looks while phones are only paired: what they see first is this old.
const PAUSE_ALONE: Duration = Duration::from_secs(5);
/// The same while a phone wants notifications.
const PAUSE_NOTIFYING: Duration = Duration::from_secs(1);
/// An editor that does not say in time what it shows shows nothing.
const EDITOR_ANSWERS: Duration = Duration::from_secs(2);
/// Some of what a connected phone shows changes with the time alone.
const AT_LEAST: Duration = Duration::from_secs(30);

/// The Companion of the chat manager. Nowhere else does it exist.
#[derive(Debug, Default)]
pub struct Phone {
    /// What the running server was started with.
    config: Option<RemoteServerConfig>,
    /// Known once the server ran or the settings looked at the devices.
    bridge: Option<RemoteBridge>,
    /// Before `serving`, so that nothing starts it while it stops.
    tasks: Vec<Task<()>>,
    serving: Option<Serving>,
    status: PhoneStatus,
    /// Something in the chats changed.
    changed: Arc<Notify>,
    /// A number for what the phones show.
    shown: Option<u64>,
    /// The projects whose Pilot and routines the phones have.
    pilots: BTreeSet<PathBuf>,
    routines: BTreeSet<PathBuf>,
    calls: BTreeMap<u64, Call>,
    /// The connections of other computers, which end by themselves.
    computers: BTreeMap<u64, Task<()>>,
    last_call: u64,
    connections: connect::Connections,
    /// The messages the phones sent to the manager before this one.
    sent_before: Vec<String>,
}

/// What the paired computers call themselves: all of them, or the one that is the device `device_id`.
fn computers_of(bridge: &RemoteBridge, device_id: Option<&str>) -> Vec<String> {
    let devices = bridge.list_devices().into_iter();
    let meant = devices.filter(|device| device_id.is_none_or(|id| id == device.id));
    let clients = meant.filter_map(|device| bridge.device_identity(&device.id));
    let computers = clients.filter(|client| client.kind == DeviceKind::Computer);
    computers.map(|client| client.id).collect()
}

/// Something changed: the phones may show it.
pub(crate) fn state_changed<T: 'static>(cx: &Cx<'_>) {
    if TypeId::of::<T>() != TypeId::of::<Phone>()
        && let Some(phone) = Reads::<Phone>::try_state(cx)
        && phone.serving.is_some()
    {
        phone.changed.notify_one();
    }
}

impl Phone {
    /// Prepares the Companion of the chat manager.
    pub(crate) fn init(cx: &mut Cx<'_>) {
        cx.set_global(Self::default());
    }

    /// Does what a phone or another computer asks for, for tests.
    #[cfg(test)]
    pub(crate) fn hear(command: RemoteCommand, cx: &mut Cx<'_>) {
        calls::run(command, cx);
    }

    /// The server for phones, once it is known.
    pub(crate) const fn bridge(&self) -> Option<&RemoteBridge> {
        self.bridge.as_ref()
    }

    #[must_use]
    pub const fn status(&self) -> &PhoneStatus {
        &self.status
    }

    /// Whether it serves phones, which keeps the computer awake when the user wants that.
    #[must_use]
    pub const fn is_serving(&self) -> bool {
        self.status.is_serving()
    }

    /// Follows the settings and what the editors told.
    pub(crate) fn follow_editors(cx: &mut Cx<'_>) {
        if !cx.has_global::<Self>() {
            return;
        }
        let config = cx
            .settings()
            .and_then(|settings| server_config(&settings.remote));
        if cx.global::<Self>().config != config {
            Self::start(config, cx);
        }
        Self::feed(cx);
    }

    fn start(config: Option<RemoteServerConfig>, cx: &mut Cx<'_>) {
        let approvals = cx
            .settings()
            .is_none_or(|settings| settings.remote.allow_approvals);
        let phone = cx.global_mut::<Self>();
        phone.config.clone_from(&config);
        phone.tasks.clear();
        let before = phone.serving.take();
        // The calls end by themselves with the server, and their editors hear it.
        phone.forget_shown();
        if let Some(bridge) = &phone.bridge {
            bridge.cancel_pairing();
            bridge.clear_workspaces();
            if config.is_some() || before.is_none() {
                bridge.set_server_status(RemoteServerStatus::Stopped);
            }
        }
        if let Some(config) = config {
            // Phones list the installed agents.
            SharedCliState::ensure_detected(cx);
            let task = cx.spawn(async move |cx| serve(config, approvals, before, cx).await);
            cx.global_mut::<Self>().tasks.push(task);
        } else if before.is_some() {
            let (closing, closed) = async_channel::bounded::<()>(1);
            let stop = cx.background_executor().spawn(async move {
                drop(before);
                drop(closing);
            });
            stop.detach();
            // Whoever turned it off relies on a port that is closed.
            let stopped = cx.spawn(async move |cx| {
                // It closes without a message.
                let _ = closed.recv().await;
                cx.update(Self::stopped);
            });
            cx.global_mut::<Self>().tasks.push(stopped);
        }
        Self::refresh_status(cx);
    }

    fn stopped(cx: &mut Cx<'_>) {
        if let Some(bridge) = &cx.global::<Self>().bridge {
            bridge.cancel_pairing();
            bridge.set_server_status(RemoteServerStatus::Stopped);
        }
        Self::refresh_status(cx);
    }

    /// The user asks for the Companion again: what kept it from starting may be gone, and the
    /// next try by itself may be minutes away.
    pub(crate) fn try_again(cx: &mut Cx<'_>) {
        if cx.has_global::<Self>() {
            let phone = cx.global::<Self>();
            let has_failed = matches!(phone.status.server, RemoteServerStatus::Failed(_));
            if let Some(config) = phone.config.clone().filter(|_| has_failed) {
                Self::start(Some(config), cx);
            }
        }
    }

    fn forget_shown(&mut self) {
        self.shown = None;
        self.pilots.clear();
        self.routines.clear();
    }

    /// The server starts with `bridge`, or the settings read the devices with it.
    pub(crate) fn use_bridge(bridge: &RemoteBridge, cx: &mut Cx<'_>) {
        let phone = cx.global_mut::<Self>();
        bridge.remember_prompts(std::mem::take(&mut phone.sent_before));
        phone.bridge = Some(bridge.clone());
        phone.forget_shown();
        Self::feed(cx);
        Self::refresh_status(cx);
    }

    fn started(serving: Serving, bridge: &RemoteBridge, cx: &mut Cx<'_>) {
        let (watched, commands) = (bridge.clone(), bridge.command_receiver());
        let follow = cx.spawn(async move |cx| follow(watched, cx).await);
        let hear = cx.spawn(async move |cx| {
            while let Ok(command) = commands.recv().await {
                cx.update(|cx| calls::run(command, cx));
            }
        });
        let told = bridge.clone();
        let tell = cx.spawn(async move |cx| tell(told, cx).await);
        let phone = cx.global_mut::<Self>();
        phone.serving = Some(serving);
        // The task that started it ends with this.
        phone.tasks.extend([follow, hear, tell]);
        Self::refresh_status(cx);
        connect::read_list(cx);
        connect::try_waiting(None, cx);
    }

    /// Tells the bridge what the editors told: settings, looks, and what only they do.
    fn feed(cx: &mut Cx<'_>) {
        let Some(bridge) = cx.global::<Self>().bridge.clone() else {
            return;
        };
        if let Some(settings) = cx.settings() {
            bridge.set_allow_approvals(settings.remote.allow_approvals);
            let connects = settings.remote.connect_devices;
            let ends = bridge.connects_devices() && !connects;
            bridge.set_connect_devices(connects);
            if ends {
                connect::try_waiting(None, cx);
            }
            bridge.set_planned_messages_enabled(settings.planned_messages);
            bridge.set_file_mentions_enabled(settings.file_mentions);
            bridge.set_read_aloud_enabled(settings.read_aloud);
        }
        bridge.set_editor_open(cx.has_editor());
        if let Some(look) = cx.editors().and_then(Editors::phone_look) {
            if let Some(theme) = &look.theme {
                bridge.set_host_theme((**theme).clone());
            }
            bridge.set_themes((*look.themes).clone());
        }
        let (pilots, routines) = cx.phone_views();
        let now: (BTreeSet<_>, BTreeSet<_>) = (
            pilots
                .iter()
                .map(|(project, _)| (*project).clone())
                .collect(),
            routines
                .iter()
                .map(|(project, _)| (*project).clone())
                .collect(),
        );
        for (project, pilot) in pilots {
            let id = workspace_id_for_path(project);
            bridge.sync_pilot(&id, &display_name(project), (**pilot).clone());
        }
        for (project, list) in routines {
            bridge.sync_routines(&workspace_id_for_path(project), Some((**list).clone()));
        }
        let phone = cx.global_mut::<Self>();
        for project in phone.pilots.difference(&now.0) {
            bridge.remove_pilot(&workspace_id_for_path(project));
        }
        for project in phone.routines.difference(&now.1) {
            bridge.sync_routines(&workspace_id_for_path(project), None);
        }
        (phone.pilots, phone.routines) = now;
    }

    /// An editor is gone, with everything it did for phones.
    pub(crate) fn editor_left(editor: ClientId, cx: &mut Cx<'_>) {
        if cx.has_global::<Self>() {
            cx.global_mut::<Self>().end_calls_of(editor);
            Self::follow_editors(cx);
        }
    }

    /// Takes over what the settings show.
    fn refresh_status(cx: &mut Cx<'_>) {
        // Each invitation is signed again and has another time, so only whether there is one counts.
        let shows = |pairing: &PhonePairing| (pairing.code.clone(), pairing.invitation.is_some());
        let phone = cx.global::<Self>();
        let status = phone.bridge.as_ref().map_or_default(|bridge| PhoneStatus {
            server: bridge.server_status(),
            devices: bridge.list_devices(),
            pairing: bridge.active_pairing().map(|pairing| PhonePairing {
                expires_at_secs: unix_secs().saturating_add(pairing.remaining_secs()),
                code: pairing.code,
                invitation: bridge.invitation(),
            }),
            computers: phone.connections.changes,
            smart: bridge.smart_status(),
        });
        let unchanged = phone.status.server == status.server
            && phone.status.devices == status.devices
            && phone.status.computers == status.computers
            && phone.status.smart == status.smart
            && phone.status.pairing.as_ref().map(shows) == status.pairing.as_ref().map(shows);
        if !unchanged {
            cx.global_mut::<Self>().status = status;
        }
    }

    /// Does what the user asks for in the settings or a terminal. `None` when the answer goes to
    /// `later`, because the devices have to be read first.
    pub(crate) fn command(
        command: PhoneCommand,
        later: impl FnOnce(Result<Answer, ChatError>, &mut Cx<'_>) + 'static,
        cx: &mut Cx<'_>,
    ) -> Option<Result<Answer, ChatError>> {
        if !cx.has_global::<Self>() {
            return Some(Ok(Answer::Nothing));
        }
        if let PhoneCommand::Follow { remote, projects } = command {
            cx.follow_phones(*remote, projects);
            return Some(Ok(Answer::Nothing));
        }
        if command == PhoneCommand::Restart {
            let config = cx.global::<Self>().config.clone();
            Self::start(config, cx);
            return Some(Ok(Answer::Nothing));
        }
        if let Some(bridge) = cx.global::<Self>().bridge.clone() {
            return Some(Self::command_with(&bridge, command, cx));
        }
        // They are not known while the Companion was never on.
        let read = cx
            .background_executor()
            .spawn(async { RemoteBridge::with_default_store(true) });
        let task = cx.spawn(async move |cx| {
            let read = read.await;
            cx.update(|cx| {
                if cx.global::<Self>().bridge.is_none() {
                    match ComputerStore::of_user() {
                        Ok(store) => connect::use_store(store, cx),
                        Err(error) => warn!(%error, "The list of other computers is not there"),
                    }
                    Self::use_bridge(&read, cx);
                }
                let bridge = cx.global::<Self>().bridge.clone().unwrap_or(read);
                let answer = Self::command_with(&bridge, command, cx);
                later(answer, cx);
            });
        });
        task.detach();
        None
    }

    fn command_with(
        bridge: &RemoteBridge,
        command: PhoneCommand,
        cx: &mut Cx<'_>,
    ) -> Result<Answer, ChatError> {
        // Another program that serves the phones keeps a list of its own.
        let own = bridge.server_status() != RemoteServerStatus::Standby;
        let mut revoked = Ok(());
        match command {
            PhoneCommand::StartPairing => {
                let started = bridge.start_pairing();
                started.map_err(|err| ChatError::Message(err.to_string()))?;
            }
            PhoneCommand::CancelPairing => bridge.cancel_pairing(),
            PhoneCommand::Revoke { device_id } if own => {
                let computers = computers_of(bridge, Some(&device_id));
                revoked = bridge.revoke_device(&device_id).map(|_| ());
                connect::end(computers, EndedBy::User, cx);
            }
            PhoneCommand::RevokeAll if own => {
                let computers = computers_of(bridge, None);
                revoked = bridge.revoke_all_devices();
                connect::end(computers, EndedBy::User, cx);
            }
            PhoneCommand::RemoveComputer { host_id, blocks } if own => {
                revoked = bridge.remove_computer(&host_id, blocks);
                let by = if blocks {
                    EndedBy::User
                } else {
                    EndedBy::Other
                };
                connect::end(vec![host_id], by, cx);
                connect::read_list(cx);
            }
            // The editor asks for this also when it changed the list of computers.
            PhoneCommand::Look => connect::read_list(cx),
            PhoneCommand::Restart
            | PhoneCommand::Follow { .. }
            | PhoneCommand::Revoke { .. }
            | PhoneCommand::RemoveComputer { .. }
            | PhoneCommand::RevokeAll => {}
        }
        Self::refresh_status(cx);
        revoked.map_err(|err| {
            ChatError::Message(format!(
                "The access ended, but the list of devices could not be saved ({err}). It comes \
                 back when the Remote Companion starts again."
            ))
        })?;
        Ok(Answer::Nothing)
    }

    /// The messages the last manager took from the phones: one that is sent again because its
    /// answer got lost is not sent twice.
    pub(crate) fn sent_before(prompts: Vec<String>, cx: &mut Cx<'_>) {
        if cx.has_global::<Self>() {
            cx.global_mut::<Self>().sent_before = prompts;
        }
    }

    /// What phones ask for from now on waits for [`Self::finish`].
    pub(crate) fn pause(cx: &mut Cx<'_>) {
        if cx.has_global::<Self>() {
            let phone = cx.global_mut::<Self>();
            phone.tasks.clear();
            phone.computers.clear();
        }
    }

    /// Stops the server before the next manager starts one, and keeps what the phones sent last.
    /// Blocks until the port is free.
    pub(crate) fn finish(cx: &mut Cx<'_>) -> Vec<String> {
        if !cx.has_global::<Self>() {
            return Vec::new();
        }
        let phone = cx.global_mut::<Self>();
        phone.tasks.clear();
        drop(phone.serving.take());
        phone.calls.clear();
        phone.computers.clear();
        let Some(bridge) = phone.bridge.take() else {
            return std::mem::take(&mut phone.sent_before);
        };
        let commands = bridge.command_receiver();
        while let Ok(command) = commands.try_recv() {
            match command {
                // An agent that starts now would end at once.
                RemoteCommand::SendPrompt {
                    workspace_id,
                    chat_id,
                    prompt,
                    images,
                    mentions,
                    reply,
                } => {
                    let kept = AgentRegistry::keep_remote_prompt(
                        &workspace_id,
                        &chat_id,
                        &prompt,
                        images,
                        &mentions,
                        cx,
                    );
                    if let Some(reply) = reply {
                        reply.respond(kept);
                    }
                }
                command => match command.for_editor() {
                    Ok((_, reach)) => reach.refuse(),
                    Err(command) => AgentRegistry::handle_remote_command(*command, cx),
                },
            }
        }
        bridge.sent_prompts()
    }
}

/// Keeps the phones and the settings up to date.
#[expect(clippy::future_not_send, reason = "runs on the thread of the logic")]
async fn follow(bridge: RemoteBridge, cx: &AsyncCx) {
    let background = cx.background_executor().clone();
    let changed = cx.update(|cx| Arc::clone(&cx.global::<Phone>().changed));
    let mut news = bridge.news();
    loop {
        news.mark_unchanged();
        let next = cx.update(|cx| look(&bridge, cx));
        if let Some(snapshots) = next.snapshots {
            // Comparing long chats takes a moment.
            let bridge = bridge.clone();
            let sync = background.spawn(async move { bridge.sync_workspaces(snapshots) });
            sync.await;
        }
        tokio::select! {
            _ = news.changed() => {}
            () = async {
                background.timer(next.pause).await;
                changed.notified().await;
            } => {}
            () = async {
                match next.at_least {
                    Some(at_least) => background.timer(at_least).await,
                    None => std::future::pending().await,
                }
            } => {}
        }
    }
}

/// Passes on what phones may want to hear of, except about a chat the user looks at here.
#[expect(clippy::future_not_send, reason = "runs on the thread of the logic")]
async fn tell(bridge: RemoteBridge, cx: &AsyncCx) {
    let notices = bridge.push_notices();
    while let Ok(notice) = notices.recv().await {
        let watched = match notice.chat() {
            Some((project, chat_id)) => is_watched(project, chat_id, cx).await,
            None => false,
        };
        if !watched {
            bridge.push(notice);
        }
    }
}

#[expect(clippy::future_not_send, reason = "runs on the thread of the logic")]
async fn is_watched(project: PathBuf, chat_id: String, cx: &AsyncCx) -> bool {
    let answers = cx.update(|cx| cx.ask_who_watches(&project, &chat_id));
    let watched = async {
        let mut answers: FuturesUnordered<_> = answers.iter().map(Receiver::recv).collect();
        while let Some(answer) = answers.next().await {
            // One that left does not show anything.
            if answer == Ok(EditorAnswer::Watched(true)) {
                return true;
            }
        }
        false
    };
    let background = cx.background_executor().clone();
    tokio::select! {
        watched = watched => watched,
        () = background.timer(EDITOR_ANSWERS) => false,
    }
}

struct Next {
    snapshots: Option<BTreeMap<String, WorkspaceSnapshot>>,
    pause: Duration,
    at_least: Option<Duration>,
}

/// Finds what the phones lack, and says when to look again.
fn look(bridge: &RemoteBridge, cx: &mut Cx<'_>) -> Next {
    Phone::refresh_status(cx);
    let has_phones = bridge.connected_clients() > 0;
    let pairing = bridge.active_pairing();
    if !has_phones && pairing.is_none() && !bridge.has_paired_devices() {
        if cx.global_mut::<Phone>().shown.take().is_some() {
            bridge.clear_workspaces();
            cx.global_mut::<Phone>().forget_shown();
        }
        return Next {
            snapshots: None,
            pause: PAUSE_ALONE,
            at_least: None,
        };
    }
    let git = cx.editors().map_or_default(Editors::phone_git);
    let shown = AgentRegistry::remote_sync_fingerprint(&git, has_phones, cx);
    let snapshots = (cx.global::<Phone>().shown != Some(shown)).then(|| {
        cx.global_mut::<Phone>().shown = Some(shown);
        AgentRegistry::build_remote_snapshots(&git, has_phones, cx)
    });
    if snapshots.is_some() {
        Phone::feed(cx);
    }
    // The code runs out without an event.
    let runs_out = pairing.map(|pairing| Duration::from_secs(pairing.remaining_secs() + 1));
    Next {
        snapshots,
        pause: match (has_phones, bridge.wants_push()) {
            (true, _) => PAUSE,
            (false, true) => PAUSE_NOTIFYING,
            (false, false) => PAUSE_ALONE,
        },
        at_least: runs_out
            .into_iter()
            .chain(has_phones.then_some(AT_LEAST))
            .min(),
    }
}
