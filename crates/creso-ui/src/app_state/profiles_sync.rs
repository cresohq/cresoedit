//! Keeps the running app in step with `agents.json` when `cresocli config` changes it.
//!
//! Every save goes through [`creso_agents::ProfilesFileSync`], which merges a change by another
//! program instead of overwriting it. Events come from the one watch on the settings folder (see
//! [`super::config_sync`]); while nothing changes the loop waits.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use creso_agents::{
    AgentProfilesConfig, ProfilesChange, ProfilesDiskCheck, ProfilesFileSync, ProfilesWrite,
};
use creso_kit::{App, AsyncApp, BorrowAppContext};
use creso_ui_shared::agent_profiles::SharedAgentProfiles;
use tracing::{info, warn};

use super::config_sync::{SETTLE_DELAY, show_error};

pub(super) enum ProfilesEvent {
    /// The watcher saw `agents.json` change.
    File,
    /// A save merged another program's change, so the saved settings differ from the app's.
    Merged(Box<ProfilesChange>),
    /// A save found a file that cannot be used and left it alone.
    HeldBack(String),
}

type SharedSync = Arc<Mutex<ProfilesFileSync>>;

fn lock(sync: &SharedSync) -> MutexGuard<'_, ProfilesFileSync> {
    sync.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Loads `agents.json` into [`SharedAgentProfiles`] and starts its writer. Send file events to
/// the returned channel.
pub(super) fn start(cx: &mut App) -> async_channel::Sender<ProfilesEvent> {
    let (sync, config) = ProfilesFileSync::load(AgentProfilesConfig::default_path());
    let sync: SharedSync = Arc::new(Mutex::new(sync));
    let (tx, rx) = async_channel::unbounded();
    let writer_sync = Arc::clone(&sync);
    let writer_tx = tx.clone();
    let writer = super::spawn_coalesced_writer(cx, move |config: AgentProfilesConfig| {
        let written = lock(&writer_sync).write(&config);
        let event = match written {
            Ok(ProfilesWrite::Merged(change)) => ProfilesEvent::Merged(change),
            Ok(ProfilesWrite::HeldBack(Some(reason))) => ProfilesEvent::HeldBack(reason),
            Ok(ProfilesWrite::Saved | ProfilesWrite::HeldBack(None)) => return,
            Err(err) => {
                warn!(?err, "Failed to save agents.json");
                return;
            }
        };
        let _ = writer_tx.try_send(event);
    });
    cx.set_global(SharedAgentProfiles::new(config, writer));
    cx.spawn(async move |cx| watch(sync, rx, cx).await).detach();
    tx
}

#[expect(
    clippy::future_not_send,
    reason = "runs on GPUI's single-threaded foreground executor via cx.spawn"
)]
async fn watch(sync: SharedSync, rx: async_channel::Receiver<ProfilesEvent>, cx: &AsyncApp) {
    while let Ok(first) = rx.recv().await {
        let mut file_changed = handle(first, cx);
        while let Ok(event) = rx.try_recv() {
            file_changed |= handle(event, cx);
        }
        if !file_changed {
            continue;
        }
        cx.background_executor().timer(SETTLE_DELAY).await;
        while let Ok(event) = rx.try_recv() {
            handle(event, cx);
        }
        let check_sync = Arc::clone(&sync);
        let checked = cx
            .background_executor()
            .spawn(async move { lock(&check_sync).check_disk() })
            .await;
        match checked {
            ProfilesDiskCheck::Unchanged => {}
            ProfilesDiskCheck::Changed(change) => cx.update(|cx| apply(&change, cx)),
            ProfilesDiskCheck::NotApplied(reason) => cx.update(|cx| show_unusable(&reason, cx)),
        }
    }
}

/// Applies a merged save right away; returns whether `event` asks for a look at the file.
fn handle(event: ProfilesEvent, cx: &AsyncApp) -> bool {
    match event {
        ProfilesEvent::File => return true,
        ProfilesEvent::Merged(change) => cx.update(|cx| apply(&change, cx)),
        ProfilesEvent::HeldBack(reason) => cx.update(|cx| show_unusable(&reason, cx)),
    }
    false
}

/// Merges settings that changed on disk into the shared ones; every window follows them. When
/// the app changed settings since `change.previous`, the result is saved so the file holds both.
fn apply(change: &ProfilesChange, cx: &mut App) {
    let ours = &cx.global::<SharedAgentProfiles>().config;
    let merged = AgentProfilesConfig::merge_three_way(&change.previous, ours, &change.config);
    let unsaved = merged != change.config;
    if merged == *ours && !unsaved {
        return;
    }
    info!("Applying agents.json changed outside the app");
    cx.update_global::<SharedAgentProfiles, _>(|profiles, _| {
        if unsaved {
            profiles.persist(merged);
        } else {
            profiles.config = merged;
        }
    });
}

fn show_unusable(reason: &str, cx: &mut App) {
    show_error(
        &tr!("agents.profiles.agents_json_cannot_be_used", reason),
        cx,
    );
}
