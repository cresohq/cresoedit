//! What a phone asks for and only an editor can do: Live, reading aloud, dictation, Creso Pilot, routines,
//! and finding files.

use std::path::PathBuf;
use std::time::Duration;

use async_channel::Sender;
use creso_kit::{App, Task};
use creso_remote::{
    FindFilesError, LiveCaller, RemoteBridge, RemoteCommand, RoutineError, workspace_id_for_path,
};
use creso_ui_agents::chats;
use creso_ui_chat::live_voice::calls;
use creso_ui_chat::phone_dictation::{self, DictationChoice};

use super::RemoteService;

/// Between two looks at the chats during a Live call: the user waits for the next word.
const LIVE_PAUSE: Duration = Duration::from_millis(40);
/// A call that did not start by then was refused.
const STARTS_WITHIN: Duration = Duration::from_secs(20);

/// Does what a phone asks for.
pub(crate) fn for_phone(command: RemoteCommand, cx: &mut App) {
    match command {
        RemoteCommand::OpenLiveCall(caller) => open_live(caller, cx),
        RemoteCommand::ReadAloud(caller) => creso_ui_chat::read_aloud::on_phone(caller, cx),
        RemoteCommand::Dictate { what, reply } => {
            let choice = DictationChoice::of(crate::app_state::config(cx));
            phone_dictation::answer(what, reply, choice, cx);
        }
        RemoteCommand::PilotControl {
            workspace_id,
            action,
        } => {
            if let Some(project) = project_by_id(&workspace_id, cx) {
                crate::pilot::remote::handle_control(&project, action, cx);
            }
        }
        RemoteCommand::Routine {
            workspace_id,
            action,
            reply,
        } => match project_by_id(&workspace_id, cx) {
            Some(project) => {
                creso_ui_pilot::routines::remote_edit::handle(&project, action, reply, cx);
            }
            None => reply.respond(Err(RoutineError::Off)),
        },
        RemoteCommand::FindFiles {
            workspace_id,
            query,
            reply,
        } => match project_by_id(&workspace_id, cx) {
            Some(project) => super::files::find(&project, query, reply, cx),
            None => reply.respond(Err(FindFilesError::NotOpen)),
        },
        RemoteCommand::RefreshGit { workspace_id } => {
            // Without a window the chat logic reads the state itself.
            let shown = project_by_id(&workspace_id, cx)
                .is_some_and(|project| crate::chats::windows::refresh_git(&project, cx));
            if !shown {
                chats::remote(RemoteCommand::RefreshGit { workspace_id }, cx);
            }
        }
        command => chats::remote(command, cx),
    }
}

/// The path of the project the phones know as `workspace_id`.
fn project_by_id(workspace_id: &str, cx: &App) -> Option<PathBuf> {
    let mut projects = chats::copy(cx)?.projects();
    let (path, _) = projects.find(|(path, _)| workspace_id_for_path(path) == workspace_id)?;
    Some(path.to_path_buf())
}

/// Opens a call once it can see the chats.
fn open_live(caller: LiveCaller, cx: &mut App) {
    cx.global_mut::<RemoteService>().live_calls += 1;
    if let Some(bridge) = &cx.global::<RemoteService>().live
        && !cx.global::<RemoteService>().live_tasks.is_empty()
    {
        // The phone comes back to its call, or another one is in a call.
        let bridge = bridge.clone();
        return crate::live_call::open(caller, bridge, cx);
    }
    let known = cx.global::<RemoteService>().live.clone();
    let allowed = cx.global::<RemoteService>().config.allow_approvals;
    let bridge = cx
        .background_executor()
        .spawn(async move { known.unwrap_or_else(|| RemoteBridge::with_default_store(allowed)) });
    cx.spawn(async move |cx| {
        let bridge = bridge.await;
        let (seen, first_look) = async_channel::bounded(1);
        cx.update(|cx| {
            // What the last call saw is gone.
            chats::forget_remote_state(cx);
            let tasks = vec![hear(&bridge, cx), follow(&bridge, seen, cx)];
            let service = cx.global_mut::<RemoteService>();
            service.live = Some(bridge.clone());
            service.live_tasks = tasks;
        });
        if first_look.recv().await.is_ok() {
            cx.update(|cx| crate::live_call::open(caller, bridge, cx));
        }
    })
    .detach();
}

/// Passes on what the user says and answers in a call.
fn hear(bridge: &RemoteBridge, cx: &App) -> Task<()> {
    let commands = bridge.command_receiver();
    cx.spawn(async move |cx| {
        while let Ok(command) = commands.recv().await {
            cx.update(|cx| for_phone(command, cx));
        }
    })
}

/// Shows the chats of the logic to the call.
fn show_chats(bridge: &RemoteBridge, seen: &Sender<()>, cx: &mut App) {
    // Calls only need the chats. Leave Git summaries to the regular phone connection.
    let (bridge, seen) = (bridge.clone(), seen.clone());
    chats::remote_state(
        std::collections::BTreeMap::new(),
        true,
        cx,
        move |snapshots, cx| {
            // Comparing long chats takes a moment.
            let sync = async move {
                bridge.sync_workspaces(snapshots);
                // Only the first time counts.
                let _ = seen.try_send(());
            };
            cx.background_executor().spawn(sync).detach();
        },
    );
}

/// Keeps what the call sees up to date until it ends, or does not start at all.
fn follow(bridge: &RemoteBridge, seen: Sender<()>, cx: &App) -> Task<()> {
    let bridge = bridge.clone();
    cx.spawn(async move |cx| {
        let (mut starts, mut calls_before) = (0, None);
        loop {
            let (busy, call) = cx.update(|cx| {
                show_chats(&bridge, &seen, cx);
                let call = cx.global::<RemoteService>().live_calls;
                (calls(cx).is_busy(), call)
            });
            if calls_before.replace(call) != Some(call) {
                starts = STARTS_WITHIN.as_millis() / LIVE_PAUSE.as_millis();
            }
            if busy {
                starts = 0;
            } else if starts == 0 {
                break;
            } else {
                starts -= 1;
            }
            cx.background_executor().timer(LIVE_PAUSE).await;
        }
        bridge.clear_workspaces();
        cx.update(|cx| {
            let service = cx.global_mut::<RemoteService>();
            // It also drops this task, which has nothing left to do.
            service.live_tasks = Vec::new();
        });
    })
}
