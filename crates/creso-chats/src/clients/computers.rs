//! Programs on other computers that show the chats: clients that come through the Remote
//! Companion.
//!
//! They see and do only what paired devices may ([`allowed`]). A lost connection does not end
//! such a client at once: with the same session it goes on where it was, so nothing it asked for
//! is done twice.

mod about;
mod allowed;
#[cfg(test)]
mod tests;

use std::time::Duration;

use async_channel::Sender;
use creso_chats_client::protocol::{
    Answer, ChatAction, Command, Enters, FromComputer, SpokenVersion, ToComputer, ToLogic,
    Versions, Welcome,
};
use creso_remote::{ComputerCaller, RemoteBridge, computer_request};
use tracing::{debug, warn};

use super::{Asker, ClientId, Clients, client, commands, connect, disconnect, receive, schedule};
use crate::agent_registry::AgentRegistry;
use crate::context::{AsyncCx, Cx, ReadCx, Reads, Task};
use crate::phone::Phone;
use crate::words::ChatError;
pub(super) use about::{about, clis};

/// A computer that connects says who it is within this time.
const ENTERS_WITHIN: Duration = Duration::from_secs(10);
/// A computer whose connection is lost can go on where it was for this long.
const COMES_BACK_WITHIN: Duration = Duration::from_mins(5);
/// The most programs of one device that are kept. The oldest leaves for a new one.
const MOST_PER_DEVICE: usize = 8;
/// The most messages that wait for a slow computer. One that confirms what it reads has never
/// more than a few.
const MOST_UNREAD: usize = 8;

/// What makes a client one on another computer.
#[derive(Debug)]
pub(super) struct Guest {
    device_id: String,
    /// The name the program gave its session.
    session: String,
    /// Where its batches go. `None` while the connection is lost.
    line: Option<Sender<ToComputer>>,
    /// The number of its last message that arrived.
    heard: u64,
    /// Counts its connections: an older one has nothing to say any more.
    connection: u64,
}

impl Guest {
    pub(super) const fn is_there(&self) -> bool {
        self.line.is_some()
    }

    /// Sends `message`. A connection that is gone is noticed by the one that listens to it.
    pub(super) fn tell(&self, message: ToComputer) {
        if let Some(line) = &self.line
            && line.try_send(message).is_err()
        {
            debug!("A computer left before it heard everything, or does not listen");
            line.close();
        }
    }
}

/// A connection of a guest.
#[derive(Debug, Clone, Copy)]
struct Connection {
    client: ClientId,
    number: u64,
}

fn bridge(cx: &Cx<'_>) -> Option<RemoteBridge> {
    cx.try_global::<Phone>()?.bridge().cloned()
}

/// Another computer connected: serves it until it is gone.
pub(crate) fn serve(caller: ComputerCaller, cx: &ReadCx<'_>) -> Task<()> {
    cx.spawn(async move |cx| {
        let Some(connection) = enter(&caller, cx).await else {
            return;
        };
        let background = cx.background_executor().clone();
        while let Ok(message) = caller.incoming.recv().await {
            // A message with images takes a moment.
            let read = background.spawn(async move { serde_json::from_str(&message) });
            let goes_on = match read.await {
                Ok(message) => cx.update(|cx| hear(connection, message, cx)),
                Err(error) => {
                    warn!(%error, "Closing the connection of a computer that is not understood");
                    false
                }
            };
            if !goes_on {
                break;
            }
        }
        cx.update(|cx| lost(connection, cx));
    })
}

/// Hears who connected and answers. `None` when nothing else can be said.
#[expect(clippy::future_not_send, reason = "runs on the thread of the logic")]
async fn enter(caller: &ComputerCaller, cx: &AsyncCx) -> Option<Connection> {
    let background = cx.background_executor().clone();
    let first = tokio::select! {
        first = caller.incoming.recv() => first.ok()?,
        () = background.timer(ENTERS_WITHIN) => return None,
    };
    let own = SpokenVersion::own();
    let same = SpokenVersion::read(&first).is_some_and(|other| own.fits(&other) == Versions::Same);
    let enters = match serde_json::from_str(&first) {
        Ok(FromComputer::Enter(enters)) if same => enters,
        _ => {
            // It says itself who needs the update. The connection closes after this.
            let welcome = ToComputer::Welcome(Welcome {
                version: own,
                heard: None,
                done: Vec::new(),
            });
            match serde_json::to_string(&welcome) {
                Ok(text) => drop(caller.outgoing.try_send(text)),
                Err(error) => warn!(%error, "Could not greet a computer"),
            }
            return None;
        }
    };
    let (line, says) = async_channel::bounded::<ToComputer>(MOST_UNREAD);
    let outgoing = caller.outgoing.clone();
    // Ends with `line`, and closes the connection then.
    let writes = background.spawn(async move {
        while let Ok(message) = says.recv().await {
            let text = serde_json::to_string(&message)
                .inspect_err(|error| warn!(%error, "A message for a computer cannot be written"));
            let Ok(text) = text else {
                break;
            };
            if outgoing.send(text).await.is_err() {
                break;
            }
        }
        outgoing.close();
    });
    writes.detach();
    cx.update(|cx| welcome(&caller.device_id, enters, line, cx))
}

/// Finds the session, or starts one.
fn welcome(
    device_id: &str,
    enters: Enters,
    line: Sender<ToComputer>,
    cx: &mut Cx<'_>,
) -> Option<Connection> {
    let bridge = bridge(cx)?;
    if !bridge.is_device_paired(device_id) {
        return None;
    }
    let sessions = |cx: &Cx<'_>| -> Vec<(ClientId, bool)> {
        let clients = Reads::<Clients>::try_state(cx).into_iter();
        let guests = clients.flat_map(|clients| {
            let list = clients.list.iter();
            list.filter_map(|(id, client)| Some((*id, client.guest.as_ref()?)))
        });
        guests
            .filter(|(_, guest)| guest.device_id == device_id)
            .map(|(id, guest)| (id, guest.session == enters.session))
            .collect()
    };
    let of_device = sessions(cx);
    let known = of_device.iter().find(|(_, same)| *same).map(|(id, _)| *id);
    let mut done = Vec::new();
    let id = if let Some(id) = known {
        id
    } else {
        if of_device.len() >= MOST_PER_DEVICE
            && let Some((oldest, _)) = of_device.first()
        {
            disconnect(*oldest, cx);
        }
        let unanswered = enters.unanswered.into_iter();
        done.extend(
            unanswered
                .filter(|number| bridge.knows_prompt(&computer_request(&enters.session, *number))),
        );
        connect(cx)
    };
    let client = client(id, cx)?;
    if known.is_some() {
        client.confirm(enters.got);
        if client.got != client.sent {
            client.start_over();
        }
    }
    let guest = client.guest.get_or_insert_with(|| Guest {
        device_id: device_id.to_owned(),
        session: enters.session,
        line: None,
        heard: 0,
        connection: 0,
    });
    guest.connection += 1;
    guest.line = Some(line);
    let connection = Connection {
        client: id,
        number: guest.connection,
    };
    guest.tell(ToComputer::Welcome(Welcome {
        version: SpokenVersion::own(),
        heard: known.map(|_| guest.heard),
        done,
    }));
    schedule(cx);
    Some(connection)
}

/// The guest of a connection, unless it has a newer one.
fn guest<'a>(connection: Connection, cx: &'a mut Cx<'_>) -> Option<&'a mut Guest> {
    let guest = client(connection.client, cx)?.guest.as_mut()?;
    (guest.connection == connection.number).then_some(guest)
}

/// Hears what a guest says. Returns whether the connection goes on.
fn hear(connection: Connection, message: FromComputer, cx: &mut Cx<'_>) -> bool {
    let Some(guest) = guest(connection, cx) else {
        return false;
    };
    let device = guest.device_id.clone();
    if !bridge(cx).is_some_and(|bridge| bridge.is_device_paired(&device)) {
        return false;
    }
    let Some(guest) = self::guest(connection, cx) else {
        return false;
    };
    let message = match message {
        // It was sent again after a lost connection, but had arrived.
        FromComputer::Says { n, .. } if n <= guest.heard => return true,
        FromComputer::Says { n, says } => {
            guest.heard = n;
            says
        }
        FromComputer::Leaves => {
            disconnect(connection.client, cx);
            return false;
        }
        FromComputer::Enter(_) => return false,
    };
    match message {
        ToLogic::Request { number, command } => request(connection, number, command, cx),
        message @ (ToLogic::Got(_) | ToLogic::Again(_)) => {
            receive(connection.client, message, cx);
        }
        ToLogic::Editor(_)
        | ToLogic::Terminal(_)
        | ToLogic::Answer { .. }
        | ToLogic::Phone { .. } => {
            warn!("Closing the connection of a computer that claims to be an editor");
            disconnect(connection.client, cx);
        }
    }
    // It may have asked too much.
    self::guest(connection, cx).is_some()
}

fn request(connection: Connection, number: u64, command: Command, cx: &mut Cx<'_>) {
    let Some(guest) = guest(connection, cx) else {
        return;
    };
    let key = gives_work(&command).then(|| computer_request(&guest.session, number));
    let asker = Asker {
        client: connection.client,
        number,
    };
    if let Err(error) = allowed::check(&command, cx) {
        asker.answer(Err(error), cx);
        return;
    }
    if let Some((key, bridge)) = key.zip(bridge(cx)) {
        bridge.remember_prompts(vec![key]);
    }
    match command {
        // It does not keep the project open: what is available there does not depend on it.
        Command::OpenProject { .. } => asker.answer(Ok(Answer::Nothing), cx),
        Command::CloseProject { project, .. } => {
            if let Some(client) = client(connection.client, cx) {
                client.reads.remove(&project);
            }
            asker.answer(Ok(Answer::Nothing), cx);
        }
        Command::ApprovalMode { project, mode } => {
            AgentRegistry::set_workspace_approval_mode(&project, mode, cx);
            asker.answer(Ok(Answer::Nothing), cx);
        }
        command => receive(connection.client, ToLogic::Request { number, command }, cx),
    }
}

/// Whether doing `command` twice would give an agent the same work twice.
const fn gives_work(command: &Command) -> bool {
    matches!(
        command,
        Command::Start { .. }
            | Command::Routine { .. }
            | Command::Chat {
                action: ChatAction::Send { .. }
                    | ChatAction::SendQueued { .. }
                    | ChatAction::SendPlanned { .. }
                    | ChatAction::EditQueued { .. }
                    | ChatAction::FinishRewind { .. },
                ..
            }
    )
}

/// The request `number` of the guest `id` was refused: it may ask for the same again.
pub(super) fn refused(id: ClientId, number: u64, cx: &mut Cx<'_>) {
    let guest = client(id, cx).and_then(|client| client.guest.as_ref());
    let key = guest.map(|guest| computer_request(&guest.session, number));
    if let Some((key, bridge)) = key.zip(bridge(cx)) {
        bridge.forget_prompt(&key);
    }
}

/// The connection is gone. Its client waits for a new one, unless its pairing ended.
fn lost(connection: Connection, cx: &mut Cx<'_>) {
    let Some(guest) = guest(connection, cx) else {
        return;
    };
    guest.line = None;
    let device = guest.device_id.clone();
    if !bridge(cx).is_some_and(|bridge| bridge.is_device_paired(&device)) {
        disconnect(connection.client, cx);
        return;
    }
    let waits = cx.spawn(async move |cx| {
        let background = cx.background_executor().clone();
        background.timer(COMES_BACK_WITHIN).await;
        cx.update(|cx| {
            if self::guest(connection, cx).is_some_and(|guest| !guest.is_there()) {
                disconnect(connection.client, cx);
            }
        });
    });
    waits.detach();
}

/// Presses a button of Creso Pilot or does something with a routine in the editor that runs them,
/// as for a phone.
pub(super) fn ask_editor(asker: Asker, command: Command, cx: &mut Cx<'_>) -> commands::Now {
    if !cx.has_global::<Phone>() {
        return Some(Err(ChatError::NeedsEditor));
    }
    match command {
        Command::Pilot { project, action } => Some(
            Phone::pilot(&project, action, cx)
                .then_some(Answer::Nothing)
                .ok_or(ChatError::NeedsEditor),
        ),
        Command::Routine { project, action } => {
            let answer = Phone::routine(&project, action, cx);
            cx.spawn(async move |cx| {
                let answer = answer.recv().await;
                // The editor closed before it answered.
                let answer = answer.map_or(Err(ChatError::NeedsEditor), |answer| {
                    Ok(Answer::Routine(answer))
                });
                cx.update(|cx| asker.answer(answer, cx));
            })
            .detach();
            None
        }
        _ => commands::done(),
    }
}

/// How many guests are kept, for tests.
#[cfg(test)]
fn guests(cx: &Cx<'_>) -> usize {
    let clients = Reads::<Clients>::try_state(cx).into_iter();
    let list = clients.flat_map(|clients| clients.list.values());
    list.filter(|client| client.guest.is_some()).count()
}
