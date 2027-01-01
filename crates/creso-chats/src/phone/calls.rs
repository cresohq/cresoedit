//! What a phone asks for that only an editor does: Live, reading aloud, dictation, Creso Pilot,
//! routines, and finding files.

use std::path::{Path, PathBuf};

use async_channel::Receiver;
use creso_chats_client::protocol::{ForEditor, FromLogic};
use creso_remote::{
    ComputerCaller, EditorCall, EditorSays, PhoneSays, PilotControl, Reach, RemoteCommand,
    RoutineAction, RoutineAnswer, RoutineError, RoutineReply, workspace_id_for_path,
};

use super::spoken::Talk;
use super::{Phone, connect};
use crate::agent_registry::AgentRegistry;
use crate::clients::{ClientId, Clients, serve_computer};
use crate::context::{Cx, Reads, Task};
use crate::editors::PhoneViews as _;

/// A phone that waits for an editor.
#[derive(Debug)]
pub(super) struct Call {
    editor: ClientId,
    reach: Reach,
    /// The chat of a Live call.
    pub(super) talk: Option<Talk>,
    /// Passes on what the phone says.
    _hears: Task<()>,
}

/// Does what a phone asks for.
pub(super) fn run(command: RemoteCommand, cx: &mut Cx<'_>) {
    let command = match command {
        RemoteCommand::OpenComputer(caller) => return serve(caller, cx),
        RemoteCommand::Connect(call) => return connect::run(call, cx),
        command => command,
    };
    match command.for_editor() {
        Ok((call, reach)) => match editor_for(&call, cx) {
            Some(editor) => ask(editor, call, reach, cx),
            None => reach.refuse(),
        },
        Err(command) => {
            if let RemoteCommand::RefreshGit { workspace_id } = &*command
                && let Some(project) = project_of(workspace_id, cx)
                && let Some(editor) = Reads::<Clients>::state(cx).showing(&project)
            {
                // It shows the state too, and says when it has read it.
                let number = next_number(cx);
                let call = EditorCall::RefreshGit {
                    workspace_id: workspace_id.clone(),
                };
                cx.deliver(editor, FromLogic::Editor(ForEditor::Phone { number, call }));
                return;
            }
            AgentRegistry::handle_remote_command(*command, cx);
        }
    }
}

/// Serves another computer until its connection ends.
fn serve(caller: ComputerCaller, cx: &mut Cx<'_>) {
    // It is there, so what waits for it can go on.
    let phone = cx.global::<Phone>();
    if let Some(bridge) = phone
        .bridge
        .as_ref()
        .filter(|bridge| bridge.connects_devices())
        && let Some(computer) = bridge.device_identity(&caller.device_id)
    {
        connect::try_waiting(Some(computer.id), cx);
    }
    let number = next_number(cx);
    let serves = serve_computer(caller, cx);
    let task = cx.spawn(async move |cx| {
        serves.await;
        cx.update(|cx| cx.global_mut::<Phone>().computers.remove(&number));
    });
    cx.global_mut::<Phone>().computers.insert(number, task);
}

fn project_of(workspace_id: &str, cx: &Cx<'_>) -> Option<PathBuf> {
    let registry = cx.try_global::<AgentRegistry>()?;
    registry.workspace_path_by_id(workspace_id)
}

/// The editor for a call: for Creso Pilot and routines the one whose state the phones show.
fn editor_for(call: &EditorCall, cx: &Cx<'_>) -> Option<ClientId> {
    match call {
        EditorCall::Pilot { workspace_id, .. }
        | EditorCall::Routine { workspace_id, .. }
        | EditorCall::RefreshGit { workspace_id } => {
            cx.phone_editor_of(&project_of(workspace_id, cx)?)
        }
        // Only a window that shows the project has read which files there are.
        EditorCall::FindFiles { workspace_id, .. } => {
            Reads::<Clients>::state(cx).showing(&project_of(workspace_id, cx)?)
        }
        EditorCall::Live { .. } | EditorCall::ReadAloud { .. } | EditorCall::Dictate(_) => {
            cx.editor_of(Path::new("")).map(|(id, _)| id)
        }
    }
}

fn next_number(cx: &mut Cx<'_>) -> u64 {
    let phone = cx.global_mut::<Phone>();
    phone.last_call += 1;
    phone.last_call
}

fn ask(editor: ClientId, call: EditorCall, reach: Reach, cx: &mut Cx<'_>) {
    let number = next_number(cx);
    if reach.waits() {
        let talk = match &call {
            EditorCall::Live { start, .. } => Talk::new(start),
            _ => None,
        };
        let phone = reach.clone();
        let hears = cx.spawn(async move |cx| {
            loop {
                let says = phone.next().await;
                let ends = says == PhoneSays::End;
                cx.update(|cx| {
                    if matches!(
                        says,
                        PhoneSays::Live(creso_remote::LiveClientMessage::HangUp)
                    ) && let Some(call) = cx.global_mut::<Phone>().calls.get_mut(&number)
                    {
                        call.talk = None;
                    }
                    let says = ForEditor::PhoneSays { number, says };
                    cx.deliver(editor, FromLogic::Editor(says));
                    if ends {
                        cx.global_mut::<Phone>().calls.remove(&number);
                    }
                });
                if ends {
                    break;
                }
            }
        });
        let call = Call {
            editor,
            reach,
            talk,
            _hears: hears,
        };
        cx.global_mut::<Phone>().calls.insert(number, call);
    }
    cx.deliver(editor, FromLogic::Editor(ForEditor::Phone { number, call }));
}

impl Phone {
    /// Presses a button of Creso Pilot. Returns whether an editor is there for it.
    pub(crate) fn pilot(project: &Path, action: PilotControl, cx: &mut Cx<'_>) -> bool {
        let there = cx.phone_editor_of(project).is_some();
        let workspace_id = workspace_id_for_path(project);
        let command = RemoteCommand::PilotControl {
            workspace_id,
            action,
        };
        run(command, cx);
        there
    }

    /// Does something with a routine.
    pub(crate) fn routine(
        project: &Path,
        action: RoutineAction,
        cx: &mut Cx<'_>,
    ) -> Receiver<Result<RoutineAnswer, RoutineError>> {
        let (reply, answer) = RoutineReply::new();
        let workspace_id = workspace_id_for_path(project);
        let command = RemoteCommand::Routine {
            workspace_id,
            action,
            reply,
        };
        run(command, cx);
        answer
    }

    /// The editor `editor` says something to the phone of a call.
    pub(crate) fn editor_says(editor: ClientId, number: u64, says: EditorSays, cx: &mut Cx<'_>) {
        if !cx.has_global::<Self>() {
            return;
        }
        let calls = &mut cx.global_mut::<Self>().calls;
        let Some(call) = calls.get_mut(&number).filter(|call| call.editor == editor) else {
            // The phone left meanwhile.
            return;
        };
        if let EditorSays::Live(message) = &says
            && let Some(talk) = &mut call.talk
        {
            match message {
                creso_remote::LiveServerMessage::Started { .. } => talk.started = true,
                creso_remote::LiveServerMessage::Ended => talk.started = false,
                _ => {}
            }
        }
        let is_last = matches!(
            says,
            EditorSays::End
                | EditorSays::Read(_)
                | EditorSays::Routine(_)
                | EditorSays::Files(_)
                | EditorSays::Text(_)
        );
        if !call.reach.take(says) {
            cx.global_mut::<Self>().calls.remove(&number);
            if !is_last {
                // The phone is gone, and nobody listens to it any more who would say so.
                let says = PhoneSays::End;
                let end = ForEditor::PhoneSays { number, says };
                cx.deliver(editor, FromLogic::Editor(end));
            }
        }
    }

    /// The phones that waited for `editor` hear that it is gone.
    pub(super) fn end_calls_of(&mut self, editor: ClientId) {
        for (_, call) in self.calls.extract_if(.., |_, call| call.editor == editor) {
            call.reach.refuse();
        }
    }
}
