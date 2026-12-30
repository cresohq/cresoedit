//! Which phones want notifications, which are here anyway, and what there is to tell.

use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError, RwLock};
use std::time::Instant;

use async_channel::{Receiver, Sender};
use tokio::sync::watch;
use tracing::{debug, warn};

use super::{RemoteBridge, build_notification_hint};
use crate::RemoteError;
use crate::auth::AuthManager;
use crate::protocol::{RemoteRunState, RemoteServerStatus, ServerEvent, WorkspaceSnapshot};
use crate::push::send::PushService;
use crate::push::{PushKind, PushNotice, PushTarget};

/// More than this at once is not worth telling.
const MOST_WAITING: usize = 64;

#[derive(Debug)]
pub(super) struct PushState {
    /// Whether any paired phone wants notifications.
    wanted: AtomicBool,
    /// The connected phones, by device.
    present: Mutex<HashMap<String, Present>>,
    /// Bumped to have every connected phone answer.
    asked: watch::Sender<u64>,
    /// Bumped when a phone answered or left.
    signs: watch::Sender<u64>,
    /// Found, but nobody looked yet whether it is on the screen of the computer.
    found: (Sender<PushNotice>, Receiver<PushNotice>),
    /// To be sent.
    pushes: (Sender<PushNotice>, Receiver<PushNotice>),
    /// The newest notification by phone and tag, while one is on its way.
    latest: Mutex<HashMap<(String, String), u64>>,
    last_turn: AtomicU64,
    service: RwLock<PushService>,
}

#[derive(Debug)]
struct Present {
    sessions: usize,
    sign: Instant,
}

impl PushState {
    pub(super) fn new(auth: &AuthManager) -> Self {
        Self {
            wanted: AtomicBool::new(auth.push_targets().next().is_some()),
            present: Mutex::default(),
            asked: watch::Sender::new(0),
            signs: watch::Sender::new(0),
            found: async_channel::bounded(MOST_WAITING),
            pushes: async_channel::bounded(MOST_WAITING),
            latest: Mutex::default(),
            last_turn: AtomicU64::new(0),
            service: RwLock::default(),
        }
    }

    /// Call it whenever the paired devices changed.
    pub(super) fn follow(&self, auth: &AuthManager) {
        let wanted = auth.push_targets().next().is_some();
        self.wanted.store(wanted, Ordering::Relaxed);
    }
}

fn bump(number: &watch::Sender<u64>) {
    number.send_modify(|number| *number = number.wrapping_add(1));
}

/// A connected phone, as long as this lives.
#[derive(Debug)]
pub(crate) struct PresentPhone<'a> {
    bridge: &'a RemoteBridge,
    device_id: &'a str,
}

impl PresentPhone<'_> {
    /// The phone said something.
    pub(crate) fn heard(&self) {
        let push = &self.bridge.inner.push;
        if !push.wanted.load(Ordering::Relaxed) {
            return;
        }
        if let Some(present) = push.present().get_mut(self.device_id) {
            present.sign = Instant::now();
        }
        bump(&push.signs);
    }
}

impl Drop for PresentPhone<'_> {
    fn drop(&mut self) {
        let push = &self.bridge.inner.push;
        let mut phones = push.present();
        if let Some(present) = phones.get_mut(self.device_id) {
            present.sessions = present.sessions.saturating_sub(1);
            if present.sessions == 0 {
                phones.remove(self.device_id);
            }
        }
        drop(phones);
        bump(&push.signs);
    }
}

impl PushState {
    fn present(&self) -> std::sync::MutexGuard<'_, HashMap<String, Present>> {
        self.present.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The right to send a notification, until a newer one for the same chat begins.
#[derive(Debug)]
pub(crate) struct PushTurn {
    bridge: RemoteBridge,
    key: (String, String),
    number: u64,
}

impl PushTurn {
    pub(crate) fn is_latest(&self) -> bool {
        let latest = self.bridge.inner.push.latest.lock();
        let latest = latest.unwrap_or_else(PoisonError::into_inner);
        latest.get(&self.key) == Some(&self.number)
    }
}

impl Drop for PushTurn {
    fn drop(&mut self) {
        let latest = self.bridge.inner.push.latest.lock();
        let mut latest = latest.unwrap_or_else(PoisonError::into_inner);
        if latest.get(&self.key) == Some(&self.number) {
            latest.remove(&self.key);
        }
    }
}

impl RemoteBridge {
    /// Whether any phone wants notifications. While none does, nothing is compared for them.
    #[must_use]
    pub fn wants_push(&self) -> bool {
        self.inner.push.wanted.load(Ordering::Relaxed)
            && self
                .inner
                .status
                .read()
                .is_ok_and(|status| matches!(*status, RemoteServerStatus::Running { .. }))
    }

    /// What happened that phones may want to hear of. Whoever knows what is on the screen of the
    /// computer takes it and gives the rest to [`Self::push`].
    #[must_use]
    pub fn push_notices(&self) -> Receiver<PushNotice> {
        self.inner.push.found.1.clone()
    }

    /// Tells it the phones that want to hear of it and do not have the app open.
    pub fn push(&self, notice: PushNotice) {
        if self.inner.push.pushes.0.try_send(notice).is_err() {
            warn!("Too many notifications at once: one is left out");
        }
    }

    pub(crate) fn pushes(&self) -> Receiver<PushNotice> {
        self.inner.push.pushes.1.clone()
    }

    pub(super) fn found_push(&self, notice: PushNotice) {
        if self.inner.push.found.0.try_send(notice).is_err() {
            debug!("Too many notifications at once: one is left out");
        }
    }

    /// Finds what to tell about chats of projects that were known before: after a start, what
    /// happened long ago is no news.
    pub(super) fn find_pushes(
        &self,
        prev: &BTreeMap<String, WorkspaceSnapshot>,
        next: &BTreeMap<String, WorkspaceSnapshot>,
    ) {
        for (id, workspace) in next {
            let Some(before) = prev.get(id) else {
                continue;
            };
            let overview = workspace.overview.as_ref();
            let name = overview.map_or(id, |overview| &overview.name);
            for chat in &workspace.active_chats {
                let chat_id = &chat.summary.chat_id;
                let mut chats = before.active_chats.iter();
                let known = chats.find(|chat| chat.summary.chat_id == *chat_id);
                let hint = build_notification_hint(id, name, known, chat);
                if let Some(mut notice) = hint.and_then(notice_of) {
                    notice.project = Some(workspace.root_path.clone());
                    self.found_push(notice);
                }
            }
        }
    }

    /// Whether the chat moved on since: the approval was given, or the agent works again.
    pub(crate) fn is_outdated(&self, notice: &PushNotice) -> bool {
        if notice.kind == PushKind::Pilot {
            return false;
        }
        let Ok(workspaces) = self.inner.workspaces.read() else {
            return false;
        };
        let workspace = workspaces.get(&notice.workspace_id);
        let chat = workspace.and_then(|workspace| {
            let mut chats = workspace.active_chats.iter();
            chats.find(|chat| chat.summary.chat_id == notice.chat_id)
        });
        chat.is_none_or(|chat| match notice.kind {
            PushKind::Approval => chat.pending_permission.is_none() && chat.pending_plan.is_none(),
            PushKind::Error => chat.summary.run_state != RemoteRunState::Error,
            PushKind::TurnCompleted => chat.summary.run_state == RemoteRunState::Working,
            PushKind::Pilot => false,
        })
    }

    /// Whether this phone gets notifications.
    #[must_use]
    pub(crate) fn has_push(&self, device_id: &str) -> bool {
        self.push_target(device_id).is_some()
    }

    pub(crate) fn push_target(&self, device_id: &str) -> Option<PushTarget> {
        let auth = self.inner.auth.read().ok()?;
        auth.push_target(device_id).cloned()
    }

    pub(crate) fn push_targets(&self) -> Vec<(String, PushTarget)> {
        self.inner.auth.read().map_or_default(|auth| {
            auth.push_targets()
                .map(|(id, target)| (id.to_owned(), target.clone()))
                .collect()
        })
    }

    /// Keeps where the notifications of a phone go, or forgets it with `None`. `false`: the phone
    /// is not paired any more.
    pub(crate) fn set_push(
        &self,
        device_id: &str,
        target: Option<PushTarget>,
    ) -> Result<bool, RemoteError> {
        let Ok(mut auth) = self.inner.auth.write() else {
            return Err(RemoteError::Runtime(String::from("auth lock poisoned")));
        };
        let set = auth.set_push(device_id, target);
        self.inner.push.follow(&auth);
        drop(auth);
        self.tell_news();
        set
    }

    /// Forgets `target`, unless the phone has a newer one by now.
    pub(crate) fn forget_push(&self, device_id: &str, target: &PushTarget) {
        if self.push_target(device_id).as_ref() != Some(target) {
            return;
        }
        if let Err(err) = self.set_push(device_id, None) {
            warn!(%err, "Could not forget where the notifications of a phone go");
        }
    }

    pub(crate) fn present_phone<'a>(&'a self, device_id: &'a str) -> PresentPhone<'a> {
        let mut phones = self.inner.push.present();
        let present = phones
            .entry(device_id.to_owned())
            .or_insert_with(|| Present {
                sessions: 0,
                sign: Instant::now(),
            });
        present.sessions += 1;
        present.sign = Instant::now();
        PresentPhone {
            bridge: self,
            device_id,
        }
    }

    /// When a connected phone last said something.
    pub(crate) fn last_sign(&self, device_id: &str) -> Option<Instant> {
        let phones = self.inner.push.present();
        phones.get(device_id).map(|present| present.sign)
    }

    pub(crate) fn subscribe_signs(&self) -> watch::Receiver<u64> {
        self.inner.push.signs.subscribe()
    }

    /// Has every connected phone answer at once.
    pub(crate) fn ask_for_signs(&self) {
        bump(&self.inner.push.asked);
    }

    pub(crate) fn subscribe_asked_for_signs(&self) -> watch::Receiver<u64> {
        self.inner.push.asked.subscribe()
    }

    pub(crate) fn begin_push(&self, device_id: &str, tag: &str) -> PushTurn {
        let push = &self.inner.push;
        let number = push.last_turn.fetch_add(1, Ordering::Relaxed);
        let key = (device_id.to_owned(), tag.to_owned());
        let mut latest = push.latest.lock().unwrap_or_else(PoisonError::into_inner);
        latest.insert(key.clone(), number);
        drop(latest);
        PushTurn {
            bridge: self.clone(),
            key,
            number,
        }
    }

    pub(crate) fn push_service(&self) -> PushService {
        let service = self.inner.push.service.read();
        service.unwrap_or_else(PoisonError::into_inner).clone()
    }

    #[cfg(test)]
    pub(crate) fn use_push_service(&self, service: PushService) {
        let mut own = self.inner.push.service.write();
        **own.as_mut().unwrap_or_else(|own| own.get_mut()) = service;
    }
}

/// The notification for a hint that connected phones get.
pub(super) fn notice_of(hint: ServerEvent) -> Option<PushNotice> {
    let ServerEvent::NotificationHint {
        workspace_id,
        workspace_name,
        chat_id,
        chat_title,
        kind,
        message,
    } = hint
    else {
        return None;
    };
    let kind = PushKind::of_hint(&kind)?;
    Some(PushNotice {
        kind,
        workspace_id,
        workspace_name,
        chat_id: if kind == PushKind::Pilot {
            String::new()
        } else {
            chat_id
        },
        title: chat_title,
        message,
        project: None,
    })
}
