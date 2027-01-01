//! What the server really answers and accepts, recorded in `tests/api-fixtures/`. The tests of the
//! phone app (`mobile/`) read the same files, so an API change that breaks the app fails there.
//!
//! After an intended change, record again and run the app's tests (`mobile/README.md`):
//! `CRESO_UPDATE_API_FIXTURES=1 cargo test -p creso-remote api_fixtures`.

mod calls;
mod connect;
pub(in crate::server) mod desk;

use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::future::Future;
use std::net::SocketAddr;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use futures_util::{SinkExt, StreamExt};
use serde_json::{Map, Value, json};
use tokio::net::TcpStream;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;

use super::super::test_support::serve;
use super::{http_request, pair_device};
use crate::live::tests::apply;
use crate::protocol::ClientWsCommand;
use crate::{RemoteBridge, RemoteCommand, ServerEvent};

type TestResult<T = ()> = Result<T, Box<dyn Error>>;
type Socket = WebSocketStream<TcpStream>;

const UPDATE: &str = "CRESO_UPDATE_API_FIXTURES";
const CHAT: &str = "/api/v1/workspaces/ws-1/chats/chat-1?live=1";

/// Stands for a time that has to be near when the request is sent.
const SOON: u64 = 1_800_000_000;

fn fixture(name: &str) -> TestResult<Value> {
    Ok(serde_json::from_str(&std::fs::read_to_string(path(name))?)?)
}

fn path(name: &str) -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/api-fixtures")
        .join(name)
}

/// Compares `actual` with the recorded file, or records it.
fn check(name: &str, actual: &Value) -> TestResult {
    if std::env::var_os(UPDATE).is_some() {
        let mut text = serde_json::to_string_pretty(actual)?;
        text.push('\n');
        std::fs::write(path(name), text)?;
        return Ok(());
    }
    let recorded = fixture(name)?;
    let Some(place) = difference(&recorded, actual) else {
        return Ok(());
    };
    Err(format!(
        "The Remote Companion API changed ({name}{place}). If that is intended, record it with {UPDATE}=1, \
         then run the tests of the phone app (mobile/README.md)."
    )
    .into())
}

/// Where two values differ first, as a path like `/chat/end/summary`.
fn difference(recorded: &Value, actual: &Value) -> Option<String> {
    if recorded == actual {
        return None;
    }
    let inner = match (recorded, actual) {
        (Value::Object(left), Value::Object(right)) => {
            let keys: BTreeSet<&String> = left.keys().chain(right.keys()).collect();
            keys.into_iter()
                .find_map(|key| match (left.get(key), right.get(key)) {
                    (Some(left), Some(right)) => {
                        Some(format!("/{key}{}", difference(left, right)?))
                    }
                    _ => Some(format!("/{key}")),
                })
        }
        (Value::Array(left), Value::Array(right)) if left.len() == right.len() => left
            .iter()
            .zip(right)
            .enumerate()
            .find_map(|(at, (left, right))| Some(format!("/{at}{}", difference(left, right)?))),
        _ => None,
    };
    Some(inner.unwrap_or_default())
}

/// Sorts the names of removed fields (`x`) in a patch. Their order means nothing, and it depends
/// on the features `serde_json` is built with.
fn sort_removed(patch: &mut Value) {
    match patch {
        Value::Object(fields) => {
            for (key, value) in fields {
                if let ("x", Value::Array(removed)) = (key.as_str(), &mut *value) {
                    removed.sort_by_key(Value::to_string);
                }
                sort_removed(value);
            }
        }
        Value::Array(items) => items.iter_mut().for_each(sort_removed),
        _ => {}
    }
}

/// Runs `test` against a server for the desktop in [`desk`].
fn with_desk<F, Fut>(test: F) -> TestResult
where
    F: FnOnce(Desk) -> Fut,
    Fut: Future<Output = TestResult>,
{
    serve(true, None, async |addr, bridge| {
        let archive = desk::seed(&bridge)?;
        let (_, token) = pair_device(addr, &bridge, "").await?;
        test(Desk {
            addr,
            bridge,
            token,
            archive,
        })
        .await
    })
}

struct Desk {
    addr: SocketAddr,
    bridge: RemoteBridge,
    token: String,
    archive: tempfile::TempDir,
}

/// An HTTP answer and the command it caused on the desktop.
struct Exchange {
    status: u64,
    body: Value,
    command: Option<String>,
}

impl Desk {
    async fn send(&self, method: &str, path: &str, body: &str) -> TestResult<Exchange> {
        self.send_as(&self.token, method, path, body).await
    }

    async fn send_as(
        &self,
        token: &str,
        method: &str,
        path: &str,
        body: &str,
    ) -> TestResult<Exchange> {
        let request = format!(
            "{method} {path} HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let commands = self.bridge.command_receiver();
        let mut command = None;
        let response = {
            let mut response = std::pin::pin!(http_request(self.addr, &request));
            loop {
                tokio::select! {
                    response = &mut response => break response?,
                    received = commands.recv() => command = Some(run_command(received?)?),
                }
            }
        };
        if let Ok(received) = commands.try_recv() {
            command = Some(run_command(received)?);
        }
        let status = response.split(' ').nth(1).ok_or("no status")?.parse()?;
        let (_, body) = response.split_once("\r\n\r\n").ok_or("no body")?;
        Ok(Exchange {
            status,
            body: serde_json::from_str(body)
                .map_err(|err| format!("{method} {path}: {err}: {response}"))?,
            command,
        })
    }

    async fn connect(&self) -> TestResult<Socket> {
        let mut request =
            format!("ws://{}/api/v1/ws?chat_deltas=1", self.addr).into_client_request()?;
        let bearer = format!("Bearer {}", self.token).parse()?;
        request.headers_mut().insert("Authorization", bearer);
        let stream = TcpStream::connect(self.addr).await?;
        Ok(tokio_tungstenite::client_async(request, stream).await?.0)
    }
}

/// Answers a command like the desktop would and describes it.
fn run_command(mut command: RemoteCommand) -> TestResult<String> {
    let images = if let RemoteCommand::SendPrompt { images: sent, .. } = &mut command {
        std::mem::take(sent)
    } else {
        Vec::new()
    };
    let text = format!("{command:?}");
    let text = match text.split_once(", reply:") {
        Some((fields, _)) => format!("{fields} }}"),
        None => text,
    };
    match command {
        RemoteCommand::SendPrompt {
            reply: Some(reply), ..
        } => reply.respond(Ok(())),
        RemoteCommand::EditQueuedPrompt { reply, .. }
        | RemoteCommand::RemoveQueuedPrompt { reply, .. } => reply.respond(Ok(())),
        RemoteCommand::SchedulePrompt { reply, .. } => reply.respond(Ok(())),
        RemoteCommand::RespondPermission {
            reply: Some(reply), ..
        }
        | RemoteCommand::RespondPlan {
            reply: Some(reply), ..
        }
        | RemoteCommand::RespondSetup {
            reply: Some(reply), ..
        }
        | RemoteCommand::SwitchChatAccount { reply, .. }
        | RemoteCommand::SwitchChatProvider { reply, .. }
        | RemoteCommand::RestoreArchivedChat {
            reply: Some(reply), ..
        } => reply.respond(Ok(())),
        RemoteCommand::ListProviderModels { reply, .. } => reply.respond(desk::models()?),
        RemoteCommand::Routine { action, reply, .. } => reply.respond(desk::routine_answer(action)),
        RemoteCommand::ListPromptCommands { reply, .. } => reply.respond(desk::commands()?),
        RemoteCommand::FindFiles { reply, .. } => reply.respond(Ok(desk::files()?)),
        RemoteCommand::Dictate { reply, .. } => {
            reply.respond(Ok(String::from("Add a coupon for new customers")));
        }
        RemoteCommand::ReadAccountUsage { reply, .. } => reply.respond(desk::usage()?),
        _ => {}
    }
    Ok(match images.first() {
        Some(image) => format!("{text} with {} {}", images.len(), image.mime_type),
        None => text,
    })
}

/// Replaces what differs from run to run and from machine to machine.
fn settle(value: &mut Value) {
    let Some(fields) = value.as_object_mut() else {
        return;
    };
    for key in [
        "token",
        "device_id",
        "host_id",
        "host_name",
        "live_base",
        "time_zone",
    ] {
        if let Some(field) = fields.get_mut(key) {
            *field = json!(key);
        }
    }
    // Only `/me` has the offset of the machine that runs the test; a form's is set by the test.
    if fields.contains_key("api_version")
        && let Some(field) = fields.get_mut("utc_offset_secs")
    {
        *field = json!(3600);
    }
}

#[test]
fn api_fixtures_of_answers_are_current() -> TestResult {
    with_desk(|desk| async move {
        let workspace = "/api/v1/workspaces/ws-1";
        let mut answers = Map::new();
        for path in [
            "/api/v1/me",
            "/api/v1/themes",
            "/api/v1/usage",
            &format!("{workspace}/chats"),
            &format!("{workspace}/git"),
            &format!("{workspace}/routines"),
            &format!("{workspace}/routines/new"),
            &format!("{workspace}/routines/r-1"),
            &format!("{workspace}/routines/gone"),
            &format!("{workspace}/providers/claude/models"),
            &format!("{workspace}/files?q=cart"),
            &format!("{workspace}/chats/chat-1/commands"),
            CHAT,
            &format!("{workspace}/chats/old-1?live=1"),
            &format!("{workspace}/chats/gone?live=1"),
        ] {
            let mut answer = desk.send("GET", path, "").await?;
            settle(&mut answer.body);
            answers.insert(
                format!("GET {path}"),
                json!({"status": answer.status, "body": answer.body}),
            );
        }
        let path = format!("{workspace}/search");
        let body = json!({"query": "PLAN coupons"}).to_string();
        let found = desk.send("POST", &path, &body).await?;
        answers.insert(
            format!("POST {path}"),
            json!({"status": found.status, "body": found.body}),
        );
        let dictated = desk.send("POST", "/api/v1/dictation", "abcd").await?;
        answers.insert(
            String::from("POST /api/v1/dictation"),
            json!({"status": dictated.status, "body": dictated.body}),
        );
        let code = desk.bridge.start_pairing()?.code;
        for (name, code) in [("wrong code", "WRONG"), ("right code", code.as_str())] {
            let body = json!({"code": code, "device_label": "Phone"}).to_string();
            let mut answer = desk.send_as("", "POST", "/api/v1/pair", &body).await?;
            settle(&mut answer.body);
            answers.insert(
                format!("POST /api/v1/pair ({name})"),
                json!({"status": answer.status, "body": answer.body}),
            );
        }
        let refused = desk.send_as("unknown", "GET", "/api/v1/me", "").await?;
        answers.insert(
            String::from("GET /api/v1/me (revoked)"),
            json!({"status": refused.status, "body": refused.body}),
        );
        check("answers.json", &Value::Object(answers))
    })
}

/// `requests.json` lists what the app sends. Recording only fills in what the server made of it.
#[test]
fn api_fixtures_of_requests_are_accepted() -> TestResult {
    with_desk(|desk| async move {
        let mut requests = fixture("requests.json")?;
        let soon = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs() + 3600;
        for request in list(&mut requests, "http")? {
            let text = |key: &str| request.get(key).and_then(Value::as_str).map(str::to_owned);
            let method = text("method").ok_or("no method")?;
            let path = text("path").ok_or("no path")?;
            // Letters stand for the bytes of a recording.
            let mut body = text("sound")
                .unwrap_or_else(|| request.get("body").map_or_default(Value::to_string));
            if path == "/api/v1/pair" {
                body = body.replace("ABCD-EFGH-JKLM", &desk.bridge.start_pairing()?.code);
            }
            let body = body.replace(&SOON.to_string(), &soon.to_string());
            let answer = desk.send(&method, &path, &body).await?;
            assert!(
                (200..300).contains(&answer.status),
                "The app sends {method} {path} {body}, but got {} {}",
                answer.status,
                answer.body
            );
            let fields = request.as_object_mut().ok_or("not a request")?;
            if let Some(command) = answer.command {
                let command = command.replace(&soon.to_string(), &SOON.to_string());
                fields.insert(String::from("command"), json!(command));
            }
        }
        for request in list(&mut requests, "live")? {
            let command: ClientWsCommand =
                serde_json::from_value(request.get("send").ok_or("nothing to send")?.clone())?;
            let fields = request.as_object_mut().ok_or("not a request")?;
            fields.insert(String::from("command"), json!(format!("{command:?}")));
        }
        check("requests.json", &requests)
    })
}

fn list<'a>(requests: &'a mut Value, kind: &str) -> TestResult<&'a mut Vec<Value>> {
    Ok(requests
        .get_mut(kind)
        .and_then(Value::as_array_mut)
        .ok_or("no list of requests")?)
}

/// Everything one session receives, by event type; chat differences keep their order.
#[derive(Default)]
struct Received {
    events: BTreeMap<String, Value>,
    deltas: Vec<Value>,
}

impl Received {
    /// Reads events until each of `types` arrived, now or earlier.
    async fn wait_for(&mut self, socket: &mut Socket, types: &[&str]) -> TestResult {
        let mut missing: BTreeSet<&str> = types
            .iter()
            .copied()
            .filter(|kind| !self.events.contains_key(*kind))
            .collect();
        while !missing.is_empty() {
            let message = tokio::time::timeout(Duration::from_secs(60), socket.next())
                .await
                .map_err(|_| format!("still waiting for {missing:?}"))?;
            let text = match message {
                Some(Ok(Message::Text(text))) => text,
                Some(Ok(Message::Ping(_))) => continue,
                other => return Err(format!("expected an event, got {other:?}").into()),
            };
            let event: Value = serde_json::from_str(&text)?;
            let kind = event.get("type").and_then(Value::as_str).ok_or("no type")?;
            missing.remove(kind);
            if kind == "chat_delta" {
                self.deltas.push(event);
            } else {
                self.events.insert(kind.to_owned(), event);
            }
        }
        Ok(())
    }
}

#[test]
fn api_fixtures_of_live_events_are_current() -> TestResult {
    with_desk(|desk| async move {
        let mut socket = desk.connect().await?;
        let mut received = Received::default();
        received.wait_for(&mut socket, &["resync"]).await?;

        let mut base = desk.send("GET", CHAT, "").await?.body;
        let watch = json!({
            "type": "watch_chat", "watch": 1, "workspace_id": "ws-1", "chat_id": "chat-1",
            "base": base.get("live_base").ok_or("no live_base")?,
        });
        socket.send(Message::Text(watch.to_string().into())).await?;
        for (seq, state) in (1..).zip([desk::working(), desk::done()]) {
            let archive = desk.archive.path();
            let projects = desk::workspaces(desk::chat(state)?, "next", archive)?;
            desk.bridge.sync_workspaces(projects);
            received.wait_for(&mut socket, &["chat_delta"]).await?;
            let confirm = json!({"type": "confirm_chat", "watch": 1, "seq": seq});
            socket
                .send(Message::Text(confirm.to_string().into()))
                .await?;
        }

        desk.bridge.sync_pilot(
            "ws-1",
            "shop",
            serde_json::from_value(desk::pilot("paused"))?,
        );
        let routines = json!([desk::routine("r-1", true)]);
        desk.bridge
            .sync_routines("ws-1", Some(serde_json::from_value(routines)?));
        desk.bridge.set_allow_approvals(false);
        desk.bridge.set_host_theme(desk::theme("light-one", false)?);
        desk.bridge.broadcast(ServerEvent::CommandError {
            message: String::from("The project window is closed"),
        });
        received
            .wait_for(
                &mut socket,
                &[
                    "workspace_chats_changed",
                    "workspaces_updated",
                    "git_updated",
                    "notification_hint",
                    "pilot_updated",
                    "routines_updated",
                    "host_settings_updated",
                    "host_theme_updated",
                    "command_error",
                ],
            )
            .await?;
        socket
            .send(Message::Text(r#"{"type":"ping"}"#.into()))
            .await?;
        received.wait_for(&mut socket, &["pong"]).await?;

        let mut end = desk.send("GET", CHAT, "").await?.body;
        for chat in [&mut base, &mut end] {
            chat.as_object_mut()
                .and_then(|chat| chat.remove("live_base"));
        }
        let mut followed = base.clone();
        for delta in &received.deltas {
            let patch = delta.get("patch").ok_or("no patch")?;
            followed = apply(&followed, patch).ok_or("patch does not fit")?;
        }
        assert_eq!(followed, end);
        received.deltas.iter_mut().for_each(sort_removed);
        let chat = json!({"start": base, "deltas": received.deltas, "end": end});
        check(
            "live.json",
            &json!({"events": received.events, "chat": chat}),
        )
    })
}
