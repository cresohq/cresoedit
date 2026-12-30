//! Hands encrypted notifications to our push server.
//!
//! It is only a helper: when it does not answer, a few more tries follow and then the
//! notification is given up. Addresses never appear in the log.

use std::io::Read as _;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tracing::{debug, warn};

use super::message::{self, Key, Sealed};
use super::{PushNotice, PushSystem, PushTarget};
use crate::RemoteError;
use crate::state::RemoteBridge;

const SERVER: &str = "https://push.creso.dev";
/// The server in a debug build, for a stand-in on this computer.
const DEBUG_SERVER: &str = "CRESO_DEBUG_PUSH_SERVER";
const TIMEOUT: Duration = Duration::from_secs(20);
/// Its answers are a key or nothing.
const MOST_ANSWER_BYTES: u64 = 4096;

/// Our push server, and how patient to be with it and with the phones.
#[derive(Debug, Clone)]
pub(crate) struct PushService {
    pub(crate) url: String,
    /// How long a connected phone may take to show that it is still there.
    pub(crate) answers_within: Duration,
    /// Before each further try.
    pub(crate) tries_after: [Duration; 3],
}

impl Default for PushService {
    fn default() -> Self {
        Self {
            url: debug_server().unwrap_or_else(|| String::from(SERVER)),
            answers_within: Duration::from_secs(10),
            tries_after: [5, 60, 180].map(Duration::from_secs),
        }
    }
}

fn debug_server() -> Option<String> {
    if !cfg!(debug_assertions) {
        return None;
    }
    let url = std::env::var(DEBUG_SERVER).ok()?;
    let here = url.starts_with("http://127.0.0.1:") || url.starts_with("http://localhost:");
    here.then_some(url)
}

/// What became of one try.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Outcome {
    Sent,
    /// Google or Apple does not know the address any more.
    Gone,
    /// It may work later.
    Later,
    /// It will never work.
    Refused(u16),
}

#[derive(Serialize)]
struct Request<'a> {
    to: PushSystem,
    address: &'a str,
    tag: &'a str,
    message: &'a str,
}

#[derive(Deserialize)]
struct ServerKey {
    google: String,
}

impl PushService {
    fn agent(&self) -> ureq::Agent {
        ureq::Agent::config_builder()
            .https_only(!self.url.starts_with("http://"))
            .http_status_as_error(false)
            .max_redirects(0)
            .timeout_global(Some(TIMEOUT))
            .user_agent("CresoEdit")
            .build()
            .into()
    }

    /// The public key an Android phone registers with. Blocks.
    pub(crate) fn google_key(&self) -> Result<String, RemoteError> {
        let failed = |what: String| RemoteError::Push(what);
        let mut answer = self
            .agent()
            .get(format!("{}/v1/key", self.url))
            .call()
            .map_err(|err| failed(err.to_string()))?;
        if answer.status() != 200 {
            return Err(failed(format!("answered {}", answer.status())));
        }
        let mut text = String::new();
        let body = answer.body_mut().as_reader();
        body.take(MOST_ANSWER_BYTES).read_to_string(&mut text)?;
        Ok(serde_json::from_str::<ServerKey>(&text)?.google)
    }

    /// Blocks.
    fn send(&self, target: &PushTarget, sealed: &Sealed) -> Result<Outcome, RemoteError> {
        let request = Request {
            to: target.system,
            address: &target.address,
            tag: &sealed.tag,
            message: &sealed.message,
        };
        let body = serde_json::to_vec(&request)?;
        let answer = self
            .agent()
            .post(format!("{}/v1/messages", self.url))
            .content_type("application/json")
            .send(&body);
        Ok(match answer.map(|answer| answer.status().as_u16()) {
            Ok(200..=299) => Outcome::Sent,
            Ok(410) => Outcome::Gone,
            Ok(429 | 500..=599) => Outcome::Later,
            Ok(status) => Outcome::Refused(status),
            Err(err) => {
                debug!(%err, "The push server cannot be reached");
                Outcome::Later
            }
        })
    }
}

/// Sends what [`RemoteBridge::push`] takes, as long as the server for phones runs.
pub(crate) async fn run(bridge: RemoteBridge) {
    let notices = bridge.pushes();
    while let Ok(notice) = notices.recv().await {
        let since = Instant::now();
        let notice = Arc::new(notice);
        for (device_id, target) in bridge.push_targets() {
            if notice.kind.is_wanted(target.kinds) {
                let bridge = bridge.clone();
                tokio::spawn(deliver(
                    bridge,
                    device_id,
                    target,
                    Arc::clone(&notice),
                    since,
                ));
            }
        }
    }
}

async fn deliver(
    bridge: RemoteBridge,
    device_id: String,
    target: PushTarget,
    notice: Arc<PushNotice>,
    since: Instant,
) {
    let Some(key) = Key::parse(&target.key) else {
        return;
    };
    let sealed = match message::seal(&key, &notice) {
        Ok(sealed) => sealed,
        Err(err) => {
            warn!(%err, "Could not encrypt a notification for a phone");
            return;
        }
    };
    // From here on a newer notification of the same chat ends this one.
    let turn = bridge.begin_push(&device_id, &sealed.tag);
    let service = bridge.push_service();
    if is_there(&bridge, &device_id, since, service.answers_within).await {
        return;
    }
    let (sealed, service) = (Arc::new(sealed), Arc::new(service));
    let waits = std::iter::once(Duration::ZERO).chain(service.tries_after);
    for wait in waits {
        tokio::time::sleep(wait).await;
        if !turn.is_latest()
            || bridge.push_target(&device_id).as_ref() != Some(&target)
            || bridge.is_outdated(&notice)
        {
            return;
        }
        let (sends, to, what) = (Arc::clone(&service), target.clone(), Arc::clone(&sealed));
        let sent = tokio::task::spawn_blocking(move || sends.send(&to, &what)).await;
        let outcome = match sent.unwrap_or(Ok(Outcome::Later)) {
            Ok(outcome) => outcome,
            Err(err) => {
                warn!(%device_id, %err, "Could not send a notification");
                return;
            }
        };
        match outcome {
            Outcome::Sent => return,
            Outcome::Gone => {
                debug!(%device_id, "The app is gone from a phone: no more notifications for it");
                bridge.forget_push(&device_id, &target);
                return;
            }
            Outcome::Refused(status) => {
                warn!(%device_id, status, "The push server refused a notification");
                return;
            }
            Outcome::Later => {}
        }
    }
    warn!(%device_id, "Gave up on a notification: the push server does not take it");
}

/// Whether the phone has the app open: it is connected and says something after `since`. A phone
/// that lost its network looks connected for a while.
async fn is_there(
    bridge: &RemoteBridge,
    device_id: &str,
    since: Instant,
    within: Duration,
) -> bool {
    let mut signs = bridge.subscribe_signs();
    let there = async {
        loop {
            signs.mark_unchanged();
            match bridge.last_sign(device_id) {
                None => return false,
                Some(sign) if sign > since => return true,
                Some(_) => {}
            }
            if signs.changed().await.is_err() {
                return false;
            }
        }
    };
    if bridge.last_sign(device_id).is_none() {
        return false;
    }
    bridge.ask_for_signs();
    tokio::time::timeout(within, there).await.unwrap_or(false)
}
