use std::collections::BTreeMap;
use std::error::Error;
use std::io::{Read as _, Write as _};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use proptest::prelude::*;
use serde_json::Value;

use super::message::{Key, open, seal, tag};
use super::send::PushService;
use super::*;
use crate::protocol::{ChatDetailDto, RemoteRunState, WorkspaceSnapshot};
use crate::test_support::empty_chat;
use crate::{
    HINT_NO_PROVIDER, PilotRunState, PilotStatusDto, RemoteBridge, RemoteServerConfig,
    RemoteServerHandle,
};

type TestResult = Result<(), Box<dyn Error>>;

const KEY: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8";
const ALL: PushKinds = PushKinds {
    approvals: true,
    errors: true,
    finished: true,
    pilot: true,
};

fn iphone(address: char, kinds: PushKinds) -> PushTarget {
    PushTarget {
        system: PushSystem::Iphone,
        address: String::from(address).repeat(64),
        key: String::from(KEY),
        kinds,
    }
}

fn notice(kind: PushKind, message: &str) -> PushNotice {
    PushNotice {
        kind,
        workspace_id: String::from("ws-1"),
        workspace_name: String::from("shop"),
        chat_id: String::from("chat-1"),
        title: String::from("Fix the cart"),
        message: message.to_owned(),
        project: Some(PathBuf::from("/code/shop")),
    }
}

#[test]
fn only_the_phone_reads_a_notification() -> TestResult {
    let key = Key::parse(KEY).ok_or("no key")?;
    let sealed = seal(&key, &notice(PushKind::Approval, "Run `npm\n test`"))?;
    let read = open(KEY, &sealed.message).ok_or("not readable")?;
    let expected = serde_json::json!({
        "v": 1,
        "kind": "approval",
        "workspace_id": "ws-1",
        "chat_id": "chat-1",
        "tag": sealed.tag,
        "title": "Fix the cart",
        "project": "shop",
        "text": "Waits for your approval: Run `npm test`",
    });
    assert_eq!(read, expected);
    let other = KEY.replace('A', "B");
    assert_eq!(open(&other, &sealed.message), None);
    let again = seal(&key, &notice(PushKind::Approval, "Run `npm\n test`"))?;
    assert_ne!(again.message, sealed.message);
    assert_eq!(again.tag, sealed.tag);
    Ok(())
}

#[test]
fn newer_notifications_replace_the_ones_of_the_same_chat_only() -> TestResult {
    let key = Key::parse(KEY).ok_or("no key")?;
    let first = tag(&key, &notice(PushKind::Approval, "a"));
    assert_eq!(first.len(), 22);
    assert_eq!(first, tag(&key, &notice(PushKind::Error, "b")));
    let mut other = notice(PushKind::Approval, "a");
    other.chat_id = String::from("chat-2");
    assert_ne!(first, tag(&key, &other));
    let issues = ["#1", "#2"].map(|issue| tag(&key, &notice(PushKind::Pilot, issue)));
    assert_ne!(issues.first(), issues.last());
    Ok(())
}

proptest! {
    #[test]
    fn every_notification_has_a_size_the_push_server_takes(
        title in ".{0,400}", text in "[\"\\\\a-zäß\u{1}🦀 \n]{0,3000}"
    ) {
        let mut notice = notice(PushKind::Error, &text);
        notice.title = title;
        let key = Key::parse(KEY).ok_or_else(|| TestCaseError::fail("no key"))?;
        let sealed = seal(&key, &notice).map_err(|err| TestCaseError::fail(err.to_string()))?;
        let sizes = (1..=8_usize).map(|blocks| ((blocks * 256 + 28) * 4).div_ceil(3));
        prop_assert!(sizes.into_iter().any(|size| size == sealed.message.len()));
        prop_assert!(open(KEY, &sealed.message).is_some());
    }
}

#[test]
fn only_addresses_the_push_server_takes_are_kept() {
    let good_android = format!("{}:{}", "a".repeat(22), "B-_9".repeat(35));
    let hex = "0f".repeat(32);
    for (system, address, key, valid) in [
        (PushSystem::Android, good_android.as_str(), KEY, true),
        (PushSystem::Iphone, hex.as_str(), KEY, true),
        (PushSystem::IphoneDebug, hex.as_str(), KEY, true),
        (PushSystem::Iphone, good_android.as_str(), KEY, false),
        (PushSystem::Android, hex.as_str(), KEY, false),
        (PushSystem::Iphone, "../../x", KEY, false),
        (PushSystem::Iphone, hex.as_str(), "short", false),
        (PushSystem::Iphone, hex.as_str(), "", false),
    ] {
        let target = PushTarget {
            system,
            address: address.to_owned(),
            key: key.to_owned(),
            kinds: ALL,
        };
        assert_eq!(target.is_valid(), valid, "{system:?} {address} {key}");
        let shown = format!("{target:?}");
        assert!(!shown.contains(address) && !shown.contains(KEY), "{shown}");
    }
}

trait Field {
    fn field(&self, name: &str) -> &str;
}

impl Field for Value {
    fn field(&self, name: &str) -> &str {
        self.get(name).and_then(Self::as_str).unwrap_or_default()
    }
}

/// Stands in for our push server.
struct Server {
    requests: Receiver<Value>,
    service: PushService,
}

/// Answers each request with the next of `statuses` and then with 204.
fn push_server(statuses: &'static [u16]) -> Result<Server, Box<dyn Error>> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let url = format!("http://{}", listener.local_addr()?);
    let (tell, requests) = channel();
    std::thread::spawn(move || {
        let mut statuses = statuses.iter();
        for stream in listener.incoming() {
            let status = statuses.next().copied().unwrap_or(204);
            if stream.is_err() || answer(stream.ok(), status, &tell).is_none() {
                return;
            }
        }
    });
    Ok(Server {
        requests,
        service: PushService {
            url,
            answers_within: Duration::from_millis(300),
            tries_after: [Duration::from_millis(50); 3],
        },
    })
}

fn answer(stream: Option<std::net::TcpStream>, status: u16, tell: &Sender<Value>) -> Option<()> {
    let mut stream = stream?;
    let mut bytes = Vec::new();
    let body = loop {
        let mut part = [0; 4096];
        let read = stream.read(&mut part).ok()?;
        bytes.extend_from_slice(part.get(..read)?);
        let text = String::from_utf8_lossy(&bytes).into_owned();
        if let Some((head, body)) = text.split_once("\r\n\r\n") {
            let head = head.to_ascii_lowercase();
            let length = head.split("content-length: ").nth(1)?;
            let length: usize = length.lines().next()?.parse().ok()?;
            if body.len() >= length {
                break serde_json::from_str(body).ok()?;
            }
        }
        if read == 0 {
            return None;
        }
    };
    tell.send(body).ok()?;
    let answer = format!("HTTP/1.1 {status} x\r\ncontent-length: 0\r\nconnection: close\r\n\r\n");
    stream.write_all(answer.as_bytes()).ok()
}

/// A computer that serves phones, the first of which wants notifications.
struct Computer {
    bridge: RemoteBridge,
    server: Server,
    phone: String,
    path: PathBuf,
    _running: RemoteServerHandle,
    _folder: tempfile::TempDir,
}

fn pair(bridge: &RemoteBridge) -> Result<String, Box<dyn Error>> {
    let code = bridge.start_pairing()?.code;
    let paired = bridge.redeem_pairing([127, 0, 0, 1].into(), &code, Some("Phone"), None);
    Ok(paired.map_err(|err| format!("{err:?}"))?.0.id)
}

fn computer(statuses: &'static [u16], kinds: PushKinds) -> Result<Computer, Box<dyn Error>> {
    let folder = tempfile::tempdir()?;
    let path = folder.path().join("devices.json");
    let bridge = RemoteBridge::new(path.clone(), true);
    let server = push_server(statuses)?;
    bridge.use_push_service(server.service.clone());
    let config = RemoteServerConfig {
        bind_addr: String::from("127.0.0.1"),
        port: 0,
        public_url: None,
        smart_relay: None,
    };
    let running = RemoteServerHandle::start(&config, bridge.clone())?;
    let phone = pair(&bridge)?;
    assert!(!bridge.wants_push());
    assert!(bridge.set_push(&phone, Some(iphone('a', kinds)))?);
    assert!(bridge.wants_push());
    Ok(Computer {
        bridge,
        server,
        phone,
        path,
        _running: running,
        _folder: folder,
    })
}

impl Computer {
    fn show(&self, chat: ChatDetailDto) {
        self.bridge.sync_workspaces(BTreeMap::from([(
            chat.summary.workspace_id.clone(),
            WorkspaceSnapshot {
                root_path: PathBuf::from("/code/shop"),
                active_chats: vec![chat],
                ..WorkspaceSnapshot::default()
            },
        )]));
    }

    /// The kinds of what was found since the last look.
    fn found(&self) -> Vec<PushKind> {
        let notices = self.bridge.push_notices();
        std::iter::from_fn(|| notices.try_recv().ok())
            .map(|notice| notice.kind)
            .collect()
    }

    /// The chat works and then is done, which goes to the phones.
    fn finish_a_turn(&self) -> TestResult {
        self.show(chat(RemoteRunState::Working));
        self.show(chat(RemoteRunState::Idle));
        self.bridge.push(self.bridge.push_notices().try_recv()?);
        Ok(())
    }

    fn sent(&self) -> Result<Value, Box<dyn Error>> {
        Ok(self.server.requests.recv_timeout(Duration::from_secs(20))?)
    }

    fn sends_nothing_more(&self) -> bool {
        let next = self
            .server
            .requests
            .recv_timeout(Duration::from_millis(700));
        next.is_err()
    }
}

fn chat(state: RemoteRunState) -> ChatDetailDto {
    let mut chat = empty_chat();
    chat.summary.run_state = state;
    chat
}

#[test]
fn what_happens_in_a_known_chat_is_found_once() -> TestResult {
    let computer = computer(&[], ALL)?;
    computer.show(chat(RemoteRunState::Error));
    assert_eq!(computer.found(), [], "nothing is new after a start");
    computer.show(chat(RemoteRunState::Working));
    computer.show(chat(RemoteRunState::Working));
    assert_eq!(computer.found(), []);
    let mut background = chat(RemoteRunState::Idle);
    background.summary.background_task_count = 1;
    computer.show(background);
    assert_eq!(computer.found(), [], "it goes on in the background");
    computer.show(chat(RemoteRunState::Working));
    computer.show(chat(RemoteRunState::Idle));
    computer.show(chat(RemoteRunState::Idle));
    assert_eq!(computer.found(), [PushKind::TurnCompleted]);
    computer.show(chat(RemoteRunState::Error));
    assert_eq!(computer.found(), [PushKind::Error]);

    computer.bridge.set_push(&computer.phone, None)?;
    assert!(!computer.bridge.wants_push());
    computer.show(chat(RemoteRunState::Working));
    computer.show(chat(RemoteRunState::Idle));
    assert_eq!(computer.found(), [], "nobody wants it");
    Ok(())
}

#[test]
fn creso_pilot_tells_when_no_provider_is_left() -> TestResult {
    let computer = computer(&[], ALL)?;
    let pilot = |state: &str| -> Result<PilotStatusDto, serde_json::Error> {
        serde_json::from_value(serde_json::json!({
            "state": state, "state_label": "", "current": null, "retry_at": null,
            "queue": [], "results": [], "manual_tests": [],
        }))
    };
    let running = pilot("running")?;
    assert_eq!(running.state, PilotRunState::Running);
    computer.bridge.sync_pilot("ws-1", "shop", running);
    assert_eq!(computer.found(), []);
    computer
        .bridge
        .sync_pilot("ws-1", "shop", pilot("waiting")?);
    let notice = computer.bridge.push_notices().try_recv()?;
    assert_eq!(PushKind::of_hint(HINT_NO_PROVIDER), Some(notice.kind));
    assert_eq!(notice.chat(), None);
    Ok(())
}

#[test]
fn a_notification_reaches_every_phone_that_wants_its_kind() -> TestResult {
    let errors_only = PushKinds {
        approvals: false,
        errors: true,
        finished: false,
        pilot: false,
    };
    let computer = computer(&[], ALL)?;
    let other = pair(&computer.bridge)?;
    computer
        .bridge
        .set_push(&other, Some(iphone('b', errors_only)))?;
    computer.finish_a_turn()?;
    let sent = computer.sent()?;
    assert_eq!(sent.field("to"), "iphone");
    assert_eq!(sent.field("address"), "a".repeat(64));
    let read = open(KEY, sent.field("message")).ok_or("not readable")?;
    assert_eq!(read.field("kind"), "turn_completed");
    assert_eq!(read.field("tag"), sent.field("tag"));
    assert!(computer.sends_nothing_more());
    Ok(())
}

#[test]
fn a_server_that_is_down_gets_a_few_more_tries() -> TestResult {
    let computer = computer(&[503, 429, 500, 503, 503], ALL)?;
    computer.finish_a_turn()?;
    for _ in 0..4 {
        computer.sent()?;
    }
    assert!(computer.sends_nothing_more());
    assert!(computer.bridge.has_push(&computer.phone));
    Ok(())
}

#[test]
fn what_is_outdated_is_not_tried_again() -> TestResult {
    let mut computer = computer(&[503], ALL)?;
    let [first, ..] = &mut computer.server.service.tries_after;
    *first = Duration::from_millis(600);
    computer
        .bridge
        .use_push_service(computer.server.service.clone());
    computer.finish_a_turn()?;
    computer.sent()?;
    computer.show(chat(RemoteRunState::Working));
    std::thread::sleep(Duration::from_millis(400));
    assert!(computer.sends_nothing_more());
    Ok(())
}

#[test]
fn a_newer_notification_ends_an_older_one_that_waits() -> TestResult {
    let mut computer = computer(&[503], ALL)?;
    let [first, ..] = &mut computer.server.service.tries_after;
    *first = Duration::from_millis(600);
    computer
        .bridge
        .use_push_service(computer.server.service.clone());
    computer.show(chat(RemoteRunState::Error));
    for text in ["old", "new"] {
        computer.bridge.push(notice(PushKind::Error, text));
        let sent = computer.sent()?;
        let read = open(KEY, sent.field("message"));
        assert_eq!(
            read.ok_or("not readable")?.field("text"),
            format!("Error: {text}")
        );
    }
    std::thread::sleep(Duration::from_millis(400));
    assert!(computer.sends_nothing_more());
    Ok(())
}

#[test]
fn an_address_that_is_gone_is_deleted() -> TestResult {
    let computer = computer(&[410], ALL)?;
    computer.finish_a_turn()?;
    computer.sent()?;
    let kept = (0..200).all(|_| {
        std::thread::sleep(Duration::from_millis(20));
        computer.bridge.has_push(&computer.phone)
    });
    assert!(!kept);
    assert!(!computer.bridge.wants_push());
    let disk = std::fs::read_to_string(&computer.path)?;
    assert!(!disk.contains(&"a".repeat(64)) && !disk.contains(KEY));
    Ok(())
}

#[test]
fn a_connected_phone_hears_of_it_only_when_it_is_really_gone() -> TestResult {
    let computer = computer(&[], ALL)?;
    let phone = computer.bridge.present_phone(&computer.phone);
    let mut asked = computer.bridge.subscribe_asked_for_signs();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    computer.finish_a_turn()?;
    runtime.block_on(asked.changed())?;
    phone.heard();
    assert!(computer.sends_nothing_more());

    // It does not answer in time.
    computer.finish_a_turn()?;
    computer.sent()?;

    computer.finish_a_turn()?;
    drop(phone);
    computer.sent()?;
    Ok(())
}

#[test]
fn a_revoked_phone_gets_nothing_and_its_address_is_deleted() -> TestResult {
    let computer = computer(&[], ALL)?;
    let kept = std::fs::read_to_string(&computer.path)?;
    assert!(kept.contains(KEY));
    let again = RemoteBridge::new(computer.path.clone(), true);
    assert_eq!(
        again.push_target(&computer.phone),
        Some(iphone('a', ALL)),
        "it is still there after a start"
    );
    assert!(computer.bridge.revoke_device(&computer.phone)?);
    assert!(!computer.bridge.wants_push());
    assert!(!std::fs::read_to_string(&computer.path)?.contains(KEY));
    assert!(
        !computer
            .bridge
            .set_push(&computer.phone, Some(iphone('a', ALL)))?
    );
    computer.bridge.push(notice(PushKind::Error, "x"));
    assert!(computer.sends_nothing_more());
    Ok(())
}

/// The app and its extension read this file in their tests.
#[test]
fn the_app_can_read_a_notification() -> TestResult {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/api-fixtures/push.json");
    let key = Key::parse(KEY).ok_or("no key")?;
    let mut notice = notice(PushKind::Approval, "Run `npm test` – \"büro\" 🚀");
    let recorded = std::env::var_os("CRESO_UPDATE_API_FIXTURES").is_none();
    if !recorded {
        let message = seal(&key, &notice)?.message;
        let contents = open(KEY, &message);
        let fixture = serde_json::json!({ "key": KEY, "message": message, "contents": contents });
        std::fs::write(&path, format!("{fixture:#}\n"))?;
    }
    let fixture: Value = serde_json::from_str(&std::fs::read_to_string(&path)?)?;
    let contents = open(KEY, fixture.field("message"));
    assert_eq!(contents.as_ref(), fixture.get("contents"));
    assert_eq!(contents, open(KEY, &seal(&key, &notice)?.message));
    notice.title.clear();
    assert_ne!(contents, open(KEY, &seal(&key, &notice)?.message));
    Ok(())
}
